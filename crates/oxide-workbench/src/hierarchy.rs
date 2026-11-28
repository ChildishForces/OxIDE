//! The gutter's hierarchy markers (D-482), IntelliJ's: what implements
//! what. A language finds a file's interfaces, their members and the
//! members of implementations (`HierarchyContribution`, from the syntax
//! alone); the file's language server says where the other end is:
//!
//! - an implementation's member gets ↑ at once (implements, or overrides
//!   when the interface's has a default), and its declaration is asked
//!   for (`textDocument/declaration`), so a click goes there;
//! - an interface and its members get ↓ once the server finds
//!   implementations (`textDocument/implementation`); a click goes to the
//!   one, or lists them.
//!
//! Everything runs off the UI thread or in the background: the scan on a
//! worker, the questions once the text has been still for `QUIET` and the
//! server has loaded the project, again when the project changes (a save,
//! a reload). Only files shown in an editor group are scanned and asked
//! about. Answers are kept for the text they were asked for; an edit keeps
//! the old answers of the items it didn't touch (matched by name) until
//! new ones come.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_lsp::{Goto, Location, uri_to_path};
use oxide_render::Icon;
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::analysis::Analysis;
use crate::language::{HierarchyContribution, HierarchyItem, HierarchyKind, file_ext};

/// How long the text must be still before the server is asked again.
const QUIET: Duration = Duration::from_millis(600);

/// A file's scan: (editor, buffer version, items).
type Scanned = (WidgetId, u64, Vec<HierarchyItem>);
/// Which of a round's implementing members override a default: (editor,
/// round, item indices).
type Classified = (WidgetId, u64, Vec<usize>);

/// What a marker click asks of the workbench.
pub enum Click {
    /// Go there.
    Jump(PathBuf, u32, u32),
    /// Choose among these.
    Choose(Vec<crate::navigation::Place>),
    /// Say this.
    Notice(String),
}

#[derive(Default)]
struct Doc {
    path: PathBuf,
    /// The buffer version `items` were found in.
    version: u64,
    items: Vec<HierarchyItem>,
    /// Per item: where the other end is, if answered.
    targets: Vec<Option<Vec<Location>>>,
    /// Per item: an implementing member that overrides a default.
    overrides: Vec<bool>,
    /// A scan running for this buffer version.
    scanning: Option<u64>,
    /// When the buffer version last changed (seen here).
    changed_at: Option<Instant>,
    /// The (buffer version, project generation) last asked about, and
    /// the round's number.
    asked: Option<(u64, u64)>,
    round: u64,
    /// Questions in flight: (tag, item).
    pending: Vec<(u64, usize)>,
    /// A click waiting for an answer: (tag, item).
    click: Option<(u64, usize)>,
    /// Bumped whenever the markers might look different.
    generation: u64,
}

pub struct Hierarchy {
    finders: Vec<HierarchyContribution>,
    docs: HashMap<WidgetId, Doc>,
    scanned: (mpsc::Sender<Scanned>, mpsc::Receiver<Scanned>),
    classified: (mpsc::Sender<Classified>, mpsc::Receiver<Classified>),
    /// A wake-up for when the text will have been still long enough.
    timer_due: Option<Instant>,
    /// Clicks answered by the server since the last look.
    pub clicks: Vec<Click>,
}

impl Default for Hierarchy {
    fn default() -> Self {
        Self {
            finders: Vec::new(),
            docs: HashMap::new(),
            scanned: mpsc::channel(),
            classified: mpsc::channel(),
            timer_due: None,
            clicks: Vec::new(),
        }
    }
}

/// An item's identity across edits: what it is, where and its name, and
/// how many before it share them.
fn identities(items: &[HierarchyItem]) -> Vec<(String, String, HierarchyKind, usize)> {
    let mut seen: HashMap<(String, String, HierarchyKind), usize> = HashMap::new();
    items
        .iter()
        .map(|i| {
            let key = (i.parent.clone(), i.name.clone(), i.kind);
            let n = seen.entry(key.clone()).or_default();
            *n += 1;
            (key.0, key.1, key.2, *n)
        })
        .collect()
}

impl Hierarchy {
    pub fn set_finders(&mut self, finders: Vec<HierarchyContribution>) {
        self.finders = finders;
        self.docs.clear();
    }

    fn finder_for(&self, path: &Path) -> Option<&HierarchyContribution> {
        let ext = file_ext(path)?;
        self.finders
            .iter()
            .find(|f| f.extensions.contains(&ext.as_str()))
    }

    /// Scan and ask about the files `shown` (editor, path), in the
    /// background; forget closed ones (`open`). Called each frame: cheap
    /// unless something changed.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        open: &[(WidgetId, PathBuf)],
        shown: &[(WidgetId, PathBuf)],
        waker: Option<&Waker>,
    ) {
        if self.finders.is_empty() {
            return;
        }
        self.docs.retain(|e, _| open.iter().any(|(o, _)| o == e));
        while let Ok((editor, version, items)) = self.scanned.1.try_recv() {
            self.found(tree, editor, version, items);
        }
        while let Ok((editor, round, overriding)) = self.classified.1.try_recv() {
            if let Some(d) = self.docs.get_mut(&editor)
                && d.round == round
            {
                for i in overriding {
                    if let Some(o) = d.overrides.get_mut(i) {
                        *o = true;
                    }
                }
                d.generation += 1;
            }
        }
        self.answers(tree, analysis);
        let now = Instant::now();
        let mut wait: Option<Instant> = None;
        for (editor, path) in shown {
            let Some(find) = self.finder_for(path).map(|f| f.find.clone()) else {
                continue;
            };
            let Some(e) = tree.get_mut_quiet::<EditorView>(*editor) else {
                continue;
            };
            let version = e.buffer.version();
            let d = self.docs.entry(*editor).or_default();
            if d.path != *path {
                *d = Doc {
                    path: path.clone(),
                    ..Default::default()
                };
            }
            // Scan the text on screen.
            if d.version != version || d.changed_at.is_none() {
                if d.scanning != Some(version) {
                    d.scanning = Some(version);
                    if d.changed_at.is_some() {
                        d.changed_at = Some(now);
                    } else {
                        // Opened: ask as soon as it's scanned.
                        d.changed_at = Some(now.checked_sub(QUIET).unwrap_or(now));
                    }
                    let rope = e.buffer.rope().clone();
                    let tx = self.scanned.0.clone();
                    let editor = *editor;
                    match waker {
                        Some(w) => {
                            let w = w.clone();
                            std::thread::spawn(move || {
                                let _ = tx.send((editor, version, find(&rope.to_string())));
                                w.wake();
                            });
                        }
                        // Tests: here.
                        None => {
                            let _ = tx.send((editor, version, find(&rope.to_string())));
                        }
                    }
                }
                continue;
            }
            // Ask, once the text is still and the server has the project.
            let key = (version, analysis.project_generation);
            if d.asked == Some(key) || d.items.is_empty() || !analysis.settled(*editor) {
                continue;
            }
            let due = d.changed_at.unwrap_or(now) + QUIET;
            if due > now {
                wait = Some(wait.map_or(due, |w| w.min(due)));
                continue;
            }
            d.asked = Some(key);
            d.round += 1;
            for (tag, _) in d.pending.drain(..) {
                analysis.cancel_ask(tag);
            }
            for (i, item) in d.items.iter().enumerate() {
                let kind = match item.kind {
                    HierarchyKind::Implementing { .. } => Goto::Declaration,
                    _ => Goto::Implementation,
                };
                let at = lsp_position(e, item);
                if let Some(tag) = analysis.ask(*editor, kind, at) {
                    d.pending.push((tag, i));
                }
            }
        }
        // Scans that arrived above for shown files.
        while let Ok((editor, version, items)) = self.scanned.1.try_recv() {
            self.found(tree, editor, version, items);
        }
        if let Some(due) = wait
            && self.timer_due.is_none_or(|t| t <= now || due < t)
            && let Some(w) = waker
        {
            self.timer_due = Some(due);
            let w = w.clone();
            std::thread::spawn(move || {
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                w.wake();
            });
        }
    }

    /// A scan finished: keep it if it's for the text on screen, with the
    /// answers of items it still has.
    fn found(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        version: u64,
        items: Vec<HierarchyItem>,
    ) {
        let Some(d) = self.docs.get_mut(&editor) else {
            return;
        };
        if d.scanning == Some(version) {
            d.scanning = None;
        }
        let current = tree
            .get_mut_quiet::<EditorView>(editor)
            .is_some_and(|e| e.buffer.version() == version);
        if !current {
            return;
        }
        let old = identities(&d.items);
        let new = identities(&items);
        let mut targets = vec![None; items.len()];
        let mut overrides = vec![false; items.len()];
        for (i, id) in new.iter().enumerate() {
            if let Some(j) = old.iter().position(|o| o == id) {
                targets[i] = d.targets.get(j).cloned().flatten();
                overrides[i] = d.overrides.get(j).copied().unwrap_or(false);
            }
        }
        // Questions asked about the old items now point at the wrong ones.
        d.pending.clear();
        d.click = None;
        d.items = items;
        d.targets = targets;
        d.overrides = overrides;
        d.version = version;
        d.asked = None;
        d.generation += 1;
    }

    /// The server's answers: kept for their items, and for a waiting
    /// click, acted on.
    fn answers(&mut self, tree: &mut WidgetTree, analysis: &mut Analysis) {
        if analysis.ask_results.is_empty() {
            return;
        }
        let results = std::mem::take(&mut analysis.ask_results);
        let mut unclaimed = Vec::new();
        for (tag, locations) in results {
            let Some((editor, d)) = self.docs.iter_mut().find(|(_, d)| {
                d.pending.iter().any(|p| p.0 == tag) || d.click.is_some_and(|c| c.0 == tag)
            }) else {
                unclaimed.push((tag, locations));
                continue;
            };
            let editor = *editor;
            let item = d
                .click
                .filter(|c| c.0 == tag)
                .map(|c| c.1)
                .or_else(|| d.pending.iter().find(|p| p.0 == tag).map(|p| p.1));
            let locations = match item {
                Some(i) => elsewhere(&d.path, &d.items[i], locations),
                None => locations,
            };
            if let Some((_, i)) = d.click.take_if(|c| c.0 == tag) {
                d.targets[i] = Some(locations.clone());
                let click = click_on(&d.items[i], &locations);
                self.clicks.push(click);
            }
            if let Some(p) = d.pending.iter().position(|p| p.0 == tag) {
                let (_, i) = d.pending.remove(p);
                d.targets[i] = Some(locations);
                d.generation += 1;
                if d.pending.is_empty() {
                    self.classify(tree, editor);
                }
            }
        }
        // Not ours: someone else's (none yet), kept for them.
        analysis.ask_results = unclaimed;
    }

    /// A round's answers are in: find which implementing members override
    /// a default, from the interfaces' files, on a worker.
    fn classify(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        let Some(d) = self.docs.get(&editor) else {
            return;
        };
        let wanted: Vec<(usize, PathBuf, u32)> = d
            .items
            .iter()
            .zip(&d.targets)
            .enumerate()
            .filter(|(_, (item, _))| matches!(item.kind, HierarchyKind::Implementing { .. }))
            .filter_map(|(i, (_, t))| {
                let l = t.as_ref()?.first()?;
                Some((i, uri_to_path(&l.uri)?, l.range.start.line))
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        // Open files' text may be newer than the disk's.
        let mut texts: HashMap<PathBuf, oxide_syntax::Rope> = HashMap::new();
        for (_, path, _) in &wanted {
            if texts.contains_key(path) {
                continue;
            }
            if let Some((other, _)) = self.docs.iter().find(|(_, o)| o.path == *path)
                && let Some(e) = tree.get_mut_quiet::<EditorView>(*other)
            {
                texts.insert(path.clone(), e.buffer.rope().clone());
            }
        }
        let finders: Vec<(Vec<&'static str>, crate::language::HasDefault)> = self
            .finders
            .iter()
            .map(|f| (f.extensions.clone(), f.has_default.clone()))
            .collect();
        let (tx, round) = (self.classified.0.clone(), d.round);
        let work = move || {
            let mut read: HashMap<PathBuf, Option<String>> = HashMap::new();
            let mut overriding = Vec::new();
            for (i, path, line) in wanted {
                let ext = file_ext(&path).unwrap_or_default();
                let Some((_, has_default)) =
                    finders.iter().find(|(e, _)| e.contains(&ext.as_str()))
                else {
                    continue;
                };
                let text = read
                    .entry(path.clone())
                    .or_insert_with(|| match texts.get(&path) {
                        Some(r) => Some(r.to_string()),
                        None => oxide_text::read_text(&path).ok().map(|(t, _)| t),
                    });
                if let Some(text) = text
                    && has_default(text, line as usize)
                {
                    overriding.push(i);
                }
            }
            let _ = tx.send((editor, round, overriding));
        };
        std::thread::spawn(work);
    }

    /// A number that changes whenever `editor`'s markers might.
    pub fn generation(&self, editor: WidgetId) -> u64 {
        self.docs.get(&editor).map_or(0, |d| d.generation)
    }

    /// `editor`'s markers: (line, icon, tooltip).
    pub fn markers(&self, editor: WidgetId) -> Vec<(usize, Icon, String)> {
        let Some(d) = self.docs.get(&editor) else {
            return Vec::new();
        };
        shown(d)
            .into_iter()
            .map(|(line, i, icon)| (line, icon.clone(), describe(&d.items[i], d.overrides[i])))
            .collect()
    }

    /// The implementing member around `line`, the innermost: its marker's
    /// line (Go to Super Method).
    pub fn super_at(&self, editor: WidgetId, line: usize) -> Option<usize> {
        let d = self.docs.get(&editor)?;
        let marked = shown(d);
        d.items
            .iter()
            .filter(|it| matches!(it.kind, HierarchyKind::Implementing { .. }))
            .filter(|it| it.line <= line && line <= it.end_line)
            .filter(|it| marked.iter().any(|m| m.0 == it.line))
            .max_by_key(|it| it.line)
            .map(|it| it.line)
    }

    /// Whether `editor` has a marker on `line`.
    pub fn marks(&self, editor: WidgetId, line: usize) -> bool {
        self.docs
            .get(&editor)
            .is_some_and(|d| shown(d).iter().any(|m| m.0 == line))
    }

    /// The marker on `line` was clicked: where to go, or `None` while the
    /// server is asked (the answer comes as one of `clicks`).
    pub fn click(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        editor: WidgetId,
        line: usize,
    ) -> Option<Click> {
        let d = self.docs.get_mut(&editor)?;
        let i = shown(d).into_iter().find(|m| m.0 == line)?.1;
        let item = d.items[i].clone();
        // Asked for this text: the answer stands. Else ask now (the
        // answer kept from before the edit may be off).
        if d.asked.is_some_and(|(v, _)| v == d.version)
            && d.pending.iter().all(|p| p.1 != i)
            && let Some(t) = &d.targets[i]
        {
            return Some(click_on(&item, t));
        }
        let kind = match item.kind {
            HierarchyKind::Implementing { .. } => Goto::Declaration,
            _ => Goto::Implementation,
        };
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let at = lsp_position(e, &item);
        match analysis.ask(editor, kind, at) {
            Some(tag) => {
                d.click = Some((tag, i));
                None
            }
            None => d.targets[i]
                .as_ref()
                .map(|t| click_on(&item, t))
                .or(Some(Click::Notice(
                    "No language server for this file".into(),
                ))),
        }
    }
}

/// The markers a file shows: (line, item, icon), the first item on a
/// line that has one.
fn shown(d: &Doc) -> Vec<(usize, usize, &'static Icon)> {
    let mut out: Vec<(usize, usize, &'static Icon)> = Vec::new();
    for (i, item) in d.items.iter().enumerate() {
        if out.iter().any(|m| m.0 == item.line) {
            continue;
        }
        let found = d.targets[i].as_ref().is_some_and(|t| !t.is_empty());
        let icon = match item.kind {
            HierarchyKind::Implementing { .. } if d.overrides[i] => {
                oxide_ui::icons::gutter_overriding()
            }
            HierarchyKind::Implementing { .. } => oxide_ui::icons::gutter_implementing(),
            HierarchyKind::Member { provided: true, .. } if found => {
                oxide_ui::icons::gutter_overridden()
            }
            HierarchyKind::Member { .. } | HierarchyKind::Interface | HierarchyKind::Type
                if found =>
            {
                oxide_ui::icons::gutter_implemented()
            }
            _ => continue,
        };
        out.push((item.line, i, icon));
    }
    out
}

/// A server's answer about `item` of `path`, without the item itself: a
/// derive's generated impl may be placed on the type's own name
/// (thiserror's `Display`), which isn't an implementation to go to.
fn elsewhere(path: &Path, item: &HierarchyItem, locations: Vec<Location>) -> Vec<Location> {
    if matches!(item.kind, HierarchyKind::Implementing { .. }) {
        return locations;
    }
    locations
        .into_iter()
        .filter(|l| {
            l.range.start.line as usize != item.line || uri_to_path(&l.uri).as_deref() != Some(path)
        })
        .collect()
}

/// Where an item's name is, as the server counts (line, UTF-16 column).
fn lsp_position(e: &mut EditorView, item: &HierarchyItem) -> (u32, u32) {
    let rope = e.buffer.rope();
    let line = item.line.min(rope.len_lines().saturating_sub(1));
    let at = (rope.line_to_char(line) + item.column).min(rope.len_chars());
    e.buffer.utf16_position(at)
}

/// A marker's tooltip: what it means, IntelliJ's words.
pub fn describe(item: &HierarchyItem, overrides: bool) -> String {
    match item.kind {
        HierarchyKind::Interface | HierarchyKind::Type => {
            format!("Has implementations of '{}'", item.name)
        }
        HierarchyKind::Member {
            provided: true,
            what,
        } => {
            format!("Is overridden: {what} '{}'", item.name)
        }
        HierarchyKind::Member { what, .. } => format!("Is implemented: {what} '{}'", item.name),
        HierarchyKind::Implementing { what } if overrides => {
            format!("Overrides {what} in '{}'", item.parent)
        }
        HierarchyKind::Implementing { what } => format!("Implements {what} in '{}'", item.parent),
    }
}

/// Where a click on `item`'s marker goes, given the server's answer.
fn click_on(item: &HierarchyItem, locations: &[Location]) -> Click {
    let mut places: Vec<crate::navigation::Place> = locations
        .iter()
        .filter_map(crate::navigation::Place::from_location)
        .collect();
    // One per line (two derives on one line are two impls).
    let mut seen = std::collections::HashSet::new();
    places.retain(|p| seen.insert((p.path.clone(), p.line)));
    match places.len() {
        0 => Click::Notice(match item.kind {
            HierarchyKind::Implementing { .. } => {
                format!("Cannot find '{}' in '{}'", item.name, item.parent)
            }
            _ => format!("No implementations of '{}' found", item.name),
        }),
        1 => {
            let p = places.remove(0);
            Click::Jump(p.path, p.line, p.column)
        }
        _ => Click::Choose(places),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: HierarchyKind) -> HierarchyItem {
        HierarchyItem {
            line: 0,
            column: 0,
            end_line: 0,
            name: "fmt".into(),
            parent: "Display".into(),
            kind,
        }
    }

    #[test]
    fn descriptions_say_what_a_marker_means() {
        use HierarchyKind::*;
        let what = "method";
        assert_eq!(
            describe(&item(Implementing { what }), false),
            "Implements method in 'Display'"
        );
        assert_eq!(
            describe(&item(Implementing { what }), true),
            "Overrides method in 'Display'"
        );
        assert_eq!(
            describe(
                &item(Member {
                    provided: false,
                    what
                }),
                false
            ),
            "Is implemented: method 'fmt'"
        );
    }

    #[test]
    fn an_item_is_not_its_own_implementation() {
        let mut ty = item(HierarchyKind::Type);
        ty.line = 7;
        let path = PathBuf::from("/p/src/error.rs");
        let at = |file: &str, line: u32| Location {
            uri: oxide_lsp::path_to_uri(Path::new(file)),
            range: oxide_lsp::Range {
                start: oxide_lsp::Position { line, character: 9 },
                end: oxide_lsp::Position {
                    line,
                    character: 17,
                },
            },
        };
        let kept = elsewhere(
            &path,
            &ty,
            vec![
                at("/p/src/error.rs", 7),
                at("/p/src/error.rs", 6),
                at("/p/src/other.rs", 7),
            ],
        );
        assert_eq!(kept.len(), 2);
        assert!(
            kept.iter()
                .all(|l| l.range.start.line != 7 || l.uri.ends_with("other.rs"))
        );
    }

    #[test]
    fn identities_survive_moves_and_tell_twins_apart() {
        let a = item(HierarchyKind::Implementing { what: "method" });
        let mut b = a.clone();
        b.line = 9;
        let ids = identities(&[a.clone(), b]);
        assert_eq!(ids[0].3, 1);
        assert_eq!(ids[1].3, 2);
        let mut moved = a;
        moved.line = 4;
        assert_eq!(identities(&[moved])[0], ids[0]);
    }
}
