//! The gutter's hierarchy markers (D-482, D-491), IntelliJ's: what
//! implements what. A language finds a file's interfaces, types, their
//! members and implementing members (`HierarchyContribution`, from the
//! syntax alone, `hierarchy_query`); its language server says where the
//! other end is, by the language's strategies:
//!
//! - **up** (an implementing member → what it implements or overrides):
//!   the server's declaration, or its implementation answered both ways,
//!   or the supertypes' definitions and a member of the same name in them
//!   (`UpStrategy::SupersByName`, up to `MAX_DEPTH` levels). A certain one
//!   (a trait impl's item, `override`) is marked at once; a candidate only
//!   once found. The interface member's default makes it O↑ rather than I↑.
//! - **down** (an interface, type or member → its implementations): the
//!   server's implementation, or its references kept where they're a
//!   supertype or an implementing member.
//!
//! **Rounds:** questions are asked once the text has been still for
//! `QUIET` and the server is idle, for a round keyed by the text's version
//! and the project's generation (a save, the server settling). A round
//! caches the server's answers and the files read on the way (on workers,
//! open editors' text first), and each item's result is worked out again
//! from them until it's complete. Only the files shown in editor groups,
//! and only items within `MARGIN` lines of the view, are asked about,
//! with at most `IN_FLIGHT` questions unanswered; a click asks at once.
//! An edit keeps the old results of the items it didn't touch (matched by
//! name) until new ones come.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_lsp::{Goto, Location, path_to_uri, uri_to_path};
use oxide_render::Icon;
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::analysis::Analysis;
use crate::language::{
    DownStrategy, HierarchyContribution, HierarchyItem, HierarchyKind, SuperName, UpStrategy,
    file_ext,
};

/// How long the text must be still before the server is asked again.
const QUIET: Duration = Duration::from_millis(600);
/// Items this many lines above or below the view are asked about too.
const MARGIN: usize = 40;
/// At most this many questions unanswered at once (a click's aside).
const IN_FLIGHT: usize = 4;
/// How many supertypes up a member is looked for by name.
const MAX_DEPTH: usize = 3;

/// A file's scan: (editor, buffer version, items).
type Scanned = (WidgetId, u64, Vec<HierarchyItem>);
/// Another file read for a round: (editor, round, path, its scan).
type FileRead = (WidgetId, u64, PathBuf, Option<Arc<ScannedFile>>);

/// A file read on the way: its items and text.
pub struct ScannedFile {
    items: Vec<HierarchyItem>,
    text: String,
}

/// A question to the server: what, in which file, where (line, UTF-16).
type AskKey = (Goto, PathBuf, u32, u32);

enum Answer {
    Pending(u64),
    Done(Vec<Location>),
}

#[derive(Default)]
struct Round {
    id: u64,
    /// (text version, project generation).
    key: Option<(u64, u64)>,
    answers: HashMap<AskKey, Answer>,
    /// `None` while being read; then the scan, if it could be read.
    files: HashMap<PathBuf, Option<Option<Arc<ScannedFile>>>>,
}

#[derive(Clone, Default)]
struct ItemState {
    /// Where the other end is, once known.
    targets: Option<Vec<Location>>,
    /// An implementing member overriding a default.
    overrides: bool,
    /// The round it was worked out in.
    round: Option<u64>,
}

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
    state: Vec<ItemState>,
    /// A scan running for this buffer version.
    scanning: Option<u64>,
    /// When the buffer version last changed (seen here).
    changed_at: Option<Instant>,
    round: Round,
    /// A clicked item waiting for its answer.
    click: Option<usize>,
    /// Bumped whenever the markers might look different.
    generation: u64,
}

pub struct Hierarchy {
    finders: Vec<HierarchyContribution>,
    docs: HashMap<WidgetId, Doc>,
    scanned: (mpsc::Sender<Scanned>, mpsc::Receiver<Scanned>),
    read: (mpsc::Sender<FileRead>, mpsc::Receiver<FileRead>),
    next_round: u64,
    /// A wake-up for when the text will have been still long enough.
    timer_due: Option<Instant>,
    /// Clicks answered since the last look.
    pub clicks: Vec<Click>,
}

impl Default for Hierarchy {
    fn default() -> Self {
        Self {
            finders: Vec::new(),
            docs: HashMap::new(),
            scanned: mpsc::channel(),
            read: mpsc::channel(),
            next_round: 1,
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

/// What working an item out still needs.
#[derive(Debug, PartialEq)]
enum Need {
    Ask(AskKey),
    Read(PathBuf),
}

/// An item's result, or what it waits for.
#[derive(Debug, PartialEq)]
enum Outcome {
    Done {
        targets: Vec<Location>,
        overrides: bool,
    },
    Waiting(Vec<Need>),
}

/// What an item is worked out with: the file's path, the language's
/// strategies (as the server allows) and the round's answers.
struct Ctx<'a> {
    path: &'a Path,
    /// The file's items (a member's owner).
    items: &'a [HierarchyItem],
    round: &'a Round,
    up: UpStrategy,
    down: Option<DownStrategy>,
    has_default: Option<&'a crate::language::HasDefault>,
}

impl Ctx<'_> {
    fn answer(&self, key: &AskKey, needs: &mut Vec<Need>) -> Option<&[Location]> {
        match self.round.answers.get(key) {
            Some(Answer::Done(l)) => Some(l),
            Some(Answer::Pending(_)) => {
                needs.push(Need::Ask(key.clone()));
                None
            }
            None => {
                needs.push(Need::Ask(key.clone()));
                None
            }
        }
    }

    /// A file read for this round: `Some(None)` if it couldn't be.
    fn file(&self, path: &Path, needs: &mut Vec<Need>) -> Option<Option<&ScannedFile>> {
        match self.round.files.get(path) {
            Some(Some(f)) => Some(f.as_deref()),
            _ => {
                needs.push(Need::Read(path.to_path_buf()));
                None
            }
        }
    }

    /// Whether the member named on `line` of a read file has a default.
    fn provided(&self, f: &ScannedFile, line: usize) -> bool {
        match self.has_default {
            Some(has) => has(&f.text, line),
            None => has_body(f.items.iter().filter(|it| it.line == line)),
        }
    }

    fn resolve(&self, item: &HierarchyItem) -> Outcome {
        let mut needs = Vec::new();
        let here = |kind: Goto| -> AskKey {
            (
                kind,
                self.path.to_path_buf(),
                item.line as u32,
                item.column16,
            )
        };
        let out = match item.kind {
            HierarchyKind::Implementing { .. } => match self.up {
                UpStrategy::SupersByName => {
                    let supers: Vec<(PathBuf, SuperName)> = item
                        .supers
                        .iter()
                        .map(|s| (self.path.to_path_buf(), s.clone()))
                        .collect();
                    let mut found = Vec::new();
                    self.by_name(&item.name, &supers, 1, &mut needs, &mut found);
                    let overrides = found.iter().any(|f| f.1);
                    Some((found.into_iter().map(|f| f.0).collect(), overrides))
                }
                strategy => {
                    let kind = if strategy == UpStrategy::Declaration {
                        Goto::Declaration
                    } else {
                        Goto::Implementation
                    };
                    self.answer(&here(kind), &mut needs).and_then(|locs| {
                        let locs = locs.to_vec();
                        let first = locs.first().and_then(|l| Some((uri_to_path(&l.uri)?, l)));
                        let overrides = match first {
                            Some((p, l)) => match self.file(&p, &mut needs)? {
                                Some(f) => self.provided(f, l.range.start.line as usize),
                                None => false,
                            },
                            None => false,
                        };
                        Some((locs, overrides))
                    })
                }
            },
            _ => match self.down {
                None => Some((Vec::new(), false)),
                Some(DownStrategy::Implementation) => self
                    .answer(&here(Goto::Implementation), &mut needs)
                    .map(|l| (elsewhere(self.path, item, l.to_vec()), false)),
                Some(DownStrategy::References) => {
                    // A member: through its type's subtypes (servers'
                    // references to a method don't include its overrides).
                    let owner = match item.kind {
                        HierarchyKind::Member { .. } => item.owner.and_then(|o| self.items.get(o)),
                        _ => None,
                    };
                    let ask_at = owner.unwrap_or(item);
                    let key: AskKey = (
                        Goto::References,
                        self.path.to_path_buf(),
                        ask_at.line as u32,
                        ask_at.column16,
                    );
                    self.answer(&key, &mut needs)
                        .map(|l| l.to_vec())
                        .and_then(|locs| {
                            let mut kept = Vec::new();
                            for l in locs {
                                let Some(p) = uri_to_path(&l.uri) else {
                                    continue;
                                };
                                let Some(Some(f)) = self.file(&p, &mut needs) else {
                                    continue;
                                };
                                let subtypes = subtypes_at(f, &l);
                                if owner.is_none() {
                                    if !subtypes.is_empty() {
                                        kept.push(l);
                                    }
                                    continue;
                                }
                                for ci in subtypes {
                                    kept.extend(
                                        f.items
                                            .iter()
                                            .filter(|it| {
                                                it.owner == Some(ci) && it.name == item.name
                                            })
                                            .take(1)
                                            .map(|it| name_location(&p, it)),
                                    );
                                }
                            }
                            needs
                                .is_empty()
                                .then(|| (elsewhere(self.path, item, kept), false))
                        })
                }
            },
        };
        match out {
            Some((targets, overrides)) if needs.is_empty() => Outcome::Done { targets, overrides },
            _ => Outcome::Waiting(needs),
        }
    }

    /// A member named `name` in the supertypes `supers` (each in its
    /// file), found by their definitions, then theirs, up to `MAX_DEPTH`:
    /// (where, whether it has a default) into `found`.
    fn by_name(
        &self,
        name: &str,
        supers: &[(PathBuf, SuperName)],
        depth: usize,
        needs: &mut Vec<Need>,
        found: &mut Vec<(Location, bool)>,
    ) {
        for (path, s) in supers {
            let key: AskKey = (Goto::Definition, path.clone(), s.line as u32, s.column16);
            let Some(defs) = self.answer(&key, needs) else {
                continue;
            };
            for d in defs {
                let Some(p) = uri_to_path(&d.uri) else {
                    continue;
                };
                let Some(Some(f)) = self.file(&p, needs) else {
                    continue;
                };
                // The interface or type defined there.
                let Some(ci) = f.items.iter().position(|it| {
                    matches!(it.kind, HierarchyKind::Interface | HierarchyKind::Type)
                        && it.line == d.range.start.line as usize
                }) else {
                    continue;
                };
                let members: Vec<&HierarchyItem> = f
                    .items
                    .iter()
                    .filter(|it| it.owner == Some(ci) && it.name == name)
                    .collect();
                if let Some(m) = members.first() {
                    found.push((
                        name_location(&p, m),
                        match self.has_default {
                            Some(has) => has(&f.text, m.line),
                            None => has_body(members.iter().copied()),
                        },
                    ));
                } else if depth < MAX_DEPTH {
                    let up: Vec<(PathBuf, SuperName)> = f.items[ci]
                        .supers
                        .iter()
                        .map(|s| (p.clone(), s.clone()))
                        .collect();
                    self.by_name(name, &up, depth + 1, needs, found);
                }
            }
        }
    }
}

/// Whether a member (its items on one line) has a body, so implementing it
/// overrides: not if it's required or abstract (`Member { provided:
/// false }`, even if it also implements a supertype's), else if it has a
/// default or itself implements one.
fn has_body<'a>(items: impl Iterator<Item = &'a HierarchyItem>) -> bool {
    let mut body = false;
    for it in items {
        match it.kind {
            HierarchyKind::Member {
                provided: false, ..
            } => return false,
            HierarchyKind::Member { provided: true, .. } | HierarchyKind::Implementing { .. } => {
                body = true
            }
            _ => {}
        }
    }
    body
}

/// The interfaces and types in read file `f` that name a reference `l` as
/// a supertype (their indices): what implements or extends what `l`
/// refers to.
fn subtypes_at(f: &ScannedFile, l: &Location) -> Vec<usize> {
    let (line, col) = (l.range.start.line as usize, l.range.start.character);
    f.items
        .iter()
        .enumerate()
        .filter(|(_, it)| matches!(it.kind, HierarchyKind::Interface | HierarchyKind::Type))
        .filter(|(_, it)| {
            it.supers
                .iter()
                .any(|s| s.line == line && s.column16 == col)
        })
        .map(|(i, _)| i)
        .collect()
}

/// Where an item's name is in `path`, as a location.
fn name_location(path: &Path, it: &HierarchyItem) -> Location {
    let len: u32 = it.name.chars().map(|c| c.len_utf16() as u32).sum();
    let at = oxide_lsp::Position {
        line: it.line as u32,
        character: it.column16,
    };
    Location {
        uri: path_to_uri(path),
        range: oxide_lsp::Range {
            start: at,
            end: oxide_lsp::Position {
                line: at.line,
                character: at.character + len,
            },
        },
    }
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
        self.receive(tree, analysis);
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
                    let work = move || {
                        let _ = tx.send((editor, version, find(&rope.to_string())));
                    };
                    spawn(work, waker);
                }
                continue;
            }
            // A new round once the text is still and the server idle.
            let key = (version, analysis.project_generation);
            if d.round.key != Some(key) && !d.items.is_empty() {
                let due = d.changed_at.unwrap_or(now) + QUIET;
                if due > now && d.click.is_none() {
                    wait = Some(wait.map_or(due, |w| w.min(due)));
                    continue;
                }
                if !analysis.settled(*editor) && d.click.is_none() {
                    continue;
                }
                for a in d.round.answers.values() {
                    if let Answer::Pending(tag) = a {
                        analysis.cancel_ask(*tag);
                    }
                }
                d.round = Round {
                    id: self.next_round,
                    key: Some(key),
                    ..Default::default()
                };
                self.next_round += 1;
            }
            if d.round.key.is_none() {
                continue;
            }
            let lines = e.visible_lines();
            let near = lines.start.saturating_sub(MARGIN)..lines.end + MARGIN;
            self.work(tree, analysis, *editor, near, open, waker);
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

    /// Scans, files read and the server's answers that came in.
    fn receive(&mut self, tree: &mut WidgetTree, analysis: &mut Analysis) {
        while let Ok((editor, version, items)) = self.scanned.1.try_recv() {
            self.found(tree, editor, version, items);
        }
        while let Ok((editor, round, path, scan)) = self.read.1.try_recv() {
            if let Some(d) = self.docs.get_mut(&editor)
                && d.round.id == round
            {
                d.round.files.insert(path, Some(scan));
            }
        }
        if analysis.ask_results.is_empty() {
            return;
        }
        let mut unclaimed = Vec::new();
        for (tag, locations) in std::mem::take(&mut analysis.ask_results) {
            let slot = self.docs.values_mut().find_map(|d| {
                d.round
                    .answers
                    .values_mut()
                    .find(|a| matches!(a, Answer::Pending(t) if *t == tag))
            });
            match slot {
                Some(a) => *a = Answer::Done(locations),
                None => unclaimed.push((tag, locations)),
            }
        }
        // Not ours: someone else's (none yet), kept for them.
        analysis.ask_results = unclaimed;
    }

    /// Work out the items near the view (and a clicked one) from what the
    /// round knows; ask and read what they still need.
    fn work(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        editor: WidgetId,
        near: std::ops::Range<usize>,
        open: &[(WidgetId, PathBuf)],
        waker: Option<&Waker>,
    ) {
        let Some(lang) = self
            .docs
            .get(&editor)
            .and_then(|d| self.finder_for(&d.path))
            .cloned()
        else {
            return;
        };
        let Some(d) = self.docs.get_mut(&editor) else {
            return;
        };
        // What the server allows.
        let up = match lang.up {
            UpStrategy::Declaration if !analysis.supports(editor, "declarationProvider") => {
                UpStrategy::SupersByName
            }
            UpStrategy::Implementation if !analysis.supports(editor, "implementationProvider") => {
                UpStrategy::SupersByName
            }
            up => up,
        };
        let down = match lang.down {
            DownStrategy::Implementation
                if !analysis.supports(editor, "implementationProvider") =>
            {
                None
            }
            DownStrategy::References if !analysis.supports(editor, "referencesProvider") => None,
            down => Some(down),
        };
        let ctx = Ctx {
            path: &d.path,
            items: &d.items,
            round: &d.round,
            up,
            down,
            has_default: lang.has_default.as_ref(),
        };
        let mut done: Vec<(usize, Vec<Location>, bool)> = Vec::new();
        let mut needs: Vec<(bool, Need)> = Vec::new();
        for (i, item) in d.items.iter().enumerate() {
            let clicked = d.click == Some(i);
            if d.state[i].round == Some(d.round.id)
                || !(clicked || near.contains(&item.line) || near.contains(&item.end_line))
            {
                continue;
            }
            match ctx.resolve(item) {
                Outcome::Done { targets, overrides } => done.push((i, targets, overrides)),
                Outcome::Waiting(n) => needs.extend(n.into_iter().map(|n| (clicked, n))),
            }
        }
        let round = d.round.id;
        for (i, targets, overrides) in done {
            let s = &mut d.state[i];
            if s.targets.as_ref() != Some(&targets) || s.overrides != overrides {
                d.generation += 1;
            }
            *s = ItemState {
                targets: Some(targets),
                overrides,
                round: Some(round),
            };
            if d.click == Some(i) {
                d.click = None;
                let t = s.targets.clone().unwrap_or_default();
                self.clicks.push(click_on(&d.items[i], &t));
            }
        }
        // Ask (a few at a time; a click's at once) and read.
        let doc_uri = analysis.uri_of(editor);
        for (urgent, need) in needs {
            match need {
                Need::Ask(key) => {
                    if d.round.answers.contains_key(&key)
                        || (!urgent && analysis.asks_in_flight() >= IN_FLIGHT)
                    {
                        continue;
                    }
                    let uri = if key.1 == d.path {
                        doc_uri.clone()
                    } else {
                        Some(path_to_uri(&key.1))
                    };
                    let tag = uri.and_then(|u| analysis.ask_in(editor, key.0, &u, (key.2, key.3)));
                    let answer = match tag {
                        Some(t) => Answer::Pending(t),
                        None => Answer::Done(Vec::new()),
                    };
                    d.round.answers.insert(key, answer);
                }
                Need::Read(path) => {
                    if d.round.files.contains_key(&path) {
                        continue;
                    }
                    d.round.files.insert(path.clone(), None);
                    let find = self
                        .finders
                        .iter()
                        .find(|f| {
                            file_ext(&path).is_some_and(|x| f.extensions.contains(&x.as_str()))
                        })
                        .map(|f| f.find.clone());
                    let rope = open.iter().find(|(_, p)| *p == path).and_then(|(e, _)| {
                        tree.get_mut_quiet::<EditorView>(*e)
                            .map(|e| e.buffer.rope().clone())
                    });
                    let tx = self.read.0.clone();
                    let work = move || {
                        let text = match rope {
                            Some(r) => Some(r.to_string()),
                            None => oxide_text::read_text(&path).ok().map(|(t, _)| t),
                        };
                        let scan = match (text, find) {
                            (Some(text), Some(find)) => Some(Arc::new(ScannedFile {
                                items: find(&text),
                                text,
                            })),
                            _ => None,
                        };
                        let _ = tx.send((editor, round, path, scan));
                    };
                    spawn(work, waker);
                }
            }
        }
    }

    /// A scan finished: keep it if it's for the text on screen, with the
    /// results of items it still has.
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
        let mut state = vec![ItemState::default(); items.len()];
        for (i, id) in new.iter().enumerate() {
            if let Some(j) = old.iter().position(|o| o == id) {
                state[i] = ItemState {
                    round: None,
                    ..d.state[j].clone()
                };
            }
        }
        d.click = None;
        d.items = items;
        d.state = state;
        d.version = version;
        d.generation += 1;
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
            .map(|(line, i, icon)| {
                (
                    line,
                    icon.clone(),
                    describe(&d.items[i], d.state[i].overrides),
                )
            })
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

    /// The `nth` marker on `line` was clicked: where to go, or `None`
    /// while the server is asked (the answer comes as one of `clicks`).
    pub fn click(
        &mut self,
        analysis: &mut Analysis,
        editor: WidgetId,
        line: usize,
        nth: usize,
    ) -> Option<Click> {
        let d = self.docs.get_mut(&editor)?;
        let i = shown(d).into_iter().filter(|m| m.0 == line).nth(nth)?.1;
        // Worked out in this round: the answer stands. Else at once.
        if d.round.key.is_some_and(|(v, _)| v == d.version) && d.state[i].round == Some(d.round.id)
        {
            let t = d.state[i].targets.clone().unwrap_or_default();
            return Some(click_on(&d.items[i], &t));
        }
        if analysis.uri_of(editor).is_none() {
            return Some(Click::Notice("No language server for this file".into()));
        }
        d.click = Some(i);
        None
    }
}

/// Run `work` on a worker, waking the UI after; in tests (no waker), here.
fn spawn(work: impl FnOnce() + Send + 'static, waker: Option<&Waker>) {
    match waker {
        Some(w) => {
            let w = w.clone();
            std::thread::spawn(move || {
                work();
                w.wake();
            });
        }
        None => work(),
    }
}

/// The markers a file shows: (line, item, icon), by line; on a line, at
/// most one up (what it implements or overrides) then one down (what
/// implements or overrides it, D-493).
fn shown(d: &Doc) -> Vec<(usize, usize, &'static Icon)> {
    let mut out: Vec<(usize, usize, &'static Icon)> = Vec::new();
    let up = |it: &HierarchyItem| matches!(it.kind, HierarchyKind::Implementing { .. });
    for (i, item) in d.items.iter().enumerate() {
        if out
            .iter()
            .any(|m| m.0 == item.line && up(&d.items[m.1]) == up(item))
        {
            continue;
        }
        let s = &d.state[i];
        let found = s.targets.as_ref().is_some_and(|t| !t.is_empty());
        let icon = match item.kind {
            HierarchyKind::Implementing { certain, .. } if certain || found => {
                if s.overrides {
                    oxide_ui::icons::gutter_overriding()
                } else {
                    oxide_ui::icons::gutter_implementing()
                }
            }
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
    // Ups before downs on a line, whatever order the items came in.
    out.sort_by_key(|m| (m.0, !up(&d.items[m.1])));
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
        // Without a supertype named (an implicit interface): what it is.
        HierarchyKind::Implementing { what: "type", .. } if item.parent.is_empty() => {
            format!("'{}' implements interfaces", item.name)
        }
        HierarchyKind::Implementing { what, .. } if item.parent.is_empty() => {
            format!("Implements an interface's {what}")
        }
        HierarchyKind::Implementing { what, .. } if overrides => {
            format!("Overrides {what} in '{}'", item.parent)
        }
        HierarchyKind::Implementing { what, .. } => {
            format!("Implements {what} in '{}'", item.parent)
        }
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
            column16: 0,
            end_line: 0,
            name: "fmt".into(),
            parent: "Display".into(),
            kind,
            supers: Vec::new(),
            owner: None,
        }
    }

    fn at(file: &str, line: u32, character: u32) -> Location {
        Location {
            uri: path_to_uri(Path::new(file)),
            range: oxide_lsp::Range {
                start: oxide_lsp::Position { line, character },
                end: oxide_lsp::Position {
                    line,
                    character: character + 3,
                },
            },
        }
    }

    const IMPLEMENTING: HierarchyKind = HierarchyKind::Implementing {
        what: "method",
        certain: false,
    };

    #[test]
    fn descriptions_say_what_a_marker_means() {
        use HierarchyKind::*;
        let what = "method";
        let certain = true;
        assert_eq!(
            describe(&item(Implementing { what, certain }), false),
            "Implements method in 'Display'"
        );
        assert_eq!(
            describe(&item(Implementing { what, certain }), true),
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
    fn implicit_interfaces_are_described_without_a_supertype() {
        let mut ty = item(HierarchyKind::Implementing {
            what: "type",
            certain: false,
        });
        ty.name = "Square".into();
        ty.parent.clear();
        assert_eq!(describe(&ty, false), "'Square' implements interfaces");
        let mut m = item(IMPLEMENTING);
        m.parent.clear();
        assert_eq!(describe(&m, false), "Implements an interface's method");
    }

    #[test]
    fn an_item_is_not_its_own_implementation() {
        let mut ty = item(HierarchyKind::Type);
        ty.line = 7;
        let path = PathBuf::from("/p/src/error.rs");
        let kept = elsewhere(
            &path,
            &ty,
            vec![
                at("/p/src/error.rs", 7, 9),
                at("/p/src/error.rs", 6, 9),
                at("/p/src/other.rs", 7, 9),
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
        let a = item(IMPLEMENTING);
        let mut b = a.clone();
        b.line = 9;
        let ids = identities(&[a.clone(), b]);
        assert_eq!(ids[0].3, 1);
        assert_eq!(ids[1].3, 2);
        let mut moved = a;
        moved.line = 4;
        assert_eq!(identities(&[moved])[0], ids[0]);
    }

    /// A read file: an interface `Base` (line 2) with `fmt` (line 3,
    /// a default), and `Mid` (line 6) extending `Base` (named on line 6,
    /// UTF-16 column 14) without `fmt`.
    fn library() -> Arc<ScannedFile> {
        let mut base = item(HierarchyKind::Interface);
        base.line = 2;
        base.name = "Base".into();
        let mut fmt = item(HierarchyKind::Member {
            provided: true,
            what: "method",
        });
        fmt.line = 3;
        fmt.column16 = 7;
        fmt.owner = Some(0);
        let mut mid = item(HierarchyKind::Interface);
        mid.line = 6;
        mid.name = "Mid".into();
        mid.supers = vec![SuperName {
            name: "Base".into(),
            line: 6,
            column16: 14,
        }];
        Arc::new(ScannedFile {
            items: vec![base, fmt, mid],
            text: String::new(),
        })
    }

    #[test]
    fn an_abstract_member_has_no_body_even_when_it_implements_one() {
        let abstract_ = item(HierarchyKind::Member {
            provided: false,
            what: "method",
        });
        let overridable = item(HierarchyKind::Member {
            provided: true,
            what: "method",
        });
        let candidate = item(IMPLEMENTING);
        assert!(!has_body([&candidate, &abstract_].into_iter()));
        assert!(has_body([&candidate, &overridable].into_iter()));
        assert!(has_body([&candidate].into_iter()));
        assert!(!has_body(std::iter::empty()));
    }

    #[test]
    fn supers_by_name_walks_up_until_the_member_is_found() {
        let here = PathBuf::from("/p/src/main.x");
        let lib = PathBuf::from("/p/src/lib.x");
        let mut it = item(IMPLEMENTING);
        it.supers = vec![SuperName {
            name: "Mid".into(),
            line: 10,
            column16: 5,
        }];
        let mut round = Round::default();
        let ctx = |round: &Round| -> Outcome {
            Ctx {
                path: &here,
                items: &[],
                round,
                up: UpStrategy::SupersByName,
                down: Some(DownStrategy::Implementation),
                has_default: None,
            }
            .resolve(&it)
        };
        // First, the definition of `Mid` as written.
        let mid_def: AskKey = (Goto::Definition, here.clone(), 10, 5);
        assert_eq!(
            ctx(&round),
            Outcome::Waiting(vec![Need::Ask(mid_def.clone())])
        );
        round
            .answers
            .insert(mid_def, Answer::Done(vec![at("/p/src/lib.x", 6, 10)]));
        // Then its file.
        assert_eq!(ctx(&round), Outcome::Waiting(vec![Need::Read(lib.clone())]));
        round.files.insert(lib.clone(), Some(Some(library())));
        // `Mid` has no `fmt`: up to `Base`, named in lib.x.
        let base_def: AskKey = (Goto::Definition, lib.clone(), 6, 14);
        assert_eq!(
            ctx(&round),
            Outcome::Waiting(vec![Need::Ask(base_def.clone())])
        );
        round
            .answers
            .insert(base_def, Answer::Done(vec![at("/p/src/lib.x", 2, 10)]));
        let Outcome::Done { targets, overrides } = ctx(&round) else {
            panic!("done");
        };
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].range.start.line, 3);
        assert_eq!(targets[0].range.start.character, 7);
        assert!(overrides, "Base's fmt has a default");
    }

    #[test]
    fn references_are_kept_where_they_implement() {
        let here = PathBuf::from("/p/src/main.x");
        let lib = PathBuf::from("/p/src/lib.x");
        let mut base = item(HierarchyKind::Interface);
        base.name = "Base".into();
        let mut round = Round::default();
        round.answers.insert(
            (Goto::References, here.clone(), 0, 0),
            Answer::Done(vec![at("/p/src/lib.x", 6, 14), at("/p/src/lib.x", 9, 1)]),
        );
        round.files.insert(lib, Some(Some(library())));
        let out = Ctx {
            path: &here,
            items: &[],
            round: &round,
            up: UpStrategy::SupersByName,
            down: Some(DownStrategy::References),
            has_default: None,
        }
        .resolve(&base);
        let Outcome::Done { targets, .. } = out else {
            panic!("done");
        };
        // Only `Mid`'s supertype list: the other is a mere use.
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].range.start.line, 6);
    }

    #[test]
    fn a_member_finds_its_overrides_through_its_types_subtypes() {
        let here = PathBuf::from("/p/src/main.x");
        let lib = PathBuf::from("/p/src/lib.x");
        // Here: `Base` and its `fmt`.
        let mut base = item(HierarchyKind::Interface);
        base.name = "Base".into();
        let mut fmt = item(HierarchyKind::Member {
            provided: true,
            what: "method",
        });
        fmt.line = 1;
        fmt.owner = Some(0);
        let items = vec![base, fmt.clone()];
        // There: `Mid` extends `Base` (line 6, column 14) and overrides
        // `fmt` on line 7.
        let mut scanned = Arc::try_unwrap(library()).ok().unwrap();
        let mut over = item(IMPLEMENTING);
        over.line = 7;
        over.column16 = 7;
        over.owner = Some(2);
        scanned.items.push(over);
        let mut round = Round::default();
        // References to `Base` (the member's type), not to `fmt`.
        round.answers.insert(
            (Goto::References, here.clone(), 0, 0),
            Answer::Done(vec![at("/p/src/lib.x", 6, 14), at("/p/src/lib.x", 9, 1)]),
        );
        round.files.insert(lib, Some(Some(Arc::new(scanned))));
        let out = Ctx {
            path: &here,
            items: &items,
            round: &round,
            up: UpStrategy::SupersByName,
            down: Some(DownStrategy::References),
            has_default: None,
        }
        .resolve(&fmt);
        let Outcome::Done { targets, .. } = out else {
            panic!("done: {out:?}");
        };
        assert_eq!(targets.len(), 1);
        assert_eq!(
            (
                targets[0].range.start.line,
                targets[0].range.start.character
            ),
            (7, 7)
        );
    }

    #[test]
    fn candidates_show_only_once_found() {
        let mut d = Doc {
            items: vec![item(IMPLEMENTING)],
            state: vec![ItemState::default()],
            ..Default::default()
        };
        assert!(shown(&d).is_empty());
        d.state[0].targets = Some(vec![at("/p/a.x", 1, 1)]);
        assert_eq!(shown(&d).len(), 1);
        d.items[0].kind = HierarchyKind::Implementing {
            what: "method",
            certain: true,
        };
        d.state[0].targets = None;
        assert_eq!(shown(&d).len(), 1, "a certain one shows at once");
    }

    #[test]
    fn a_line_shows_its_up_then_its_down() {
        let overridden = item(HierarchyKind::Member {
            provided: true,
            what: "method",
        });
        let overriding = item(IMPLEMENTING);
        let found = ItemState {
            targets: Some(vec![at("/p/a.x", 1, 1)]),
            ..Default::default()
        };
        let d = Doc {
            items: vec![overridden.clone(), overriding, overridden],
            state: vec![found.clone(), found.clone(), found],
            ..Default::default()
        };
        let shown: Vec<usize> = shown(&d).into_iter().map(|m| m.1).collect();
        assert_eq!(shown, vec![1, 0], "the up first, one down only");
    }
}
