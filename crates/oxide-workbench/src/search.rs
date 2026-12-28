//! Search Everywhere (D-081): ⇧⇧ and the Go to File / Class / Symbol and
//! Find Action shortcuts open kit's `SearchPopup` on a tab, and this module
//! answers its queries.
//!
//! - **Files:** the project's paths, listed once on a background thread
//!   (leaving out excluded folders), matched on another thread so typing
//!   never waits on a big project. File names match; a query with `/`
//!   matches the whole relative path. An empty query shows the open
//!   editors.
//! - **Classes and Symbols:** `workspace/symbol` on every running language
//!   server; Classes keeps the type kinds.
//! - **Actions:** the window's action list (Find Action's entries); the
//!   popup dispatches the chosen one itself.
//!
//! Results for a query arrive as they're ready (files first, symbols a few
//! ms later); each update replaces the popup's sections for that query.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, RwLock};

use oxide_lsp::{WorkspaceSymbol, uri_to_path};
use oxide_render::Color;
use oxide_ui::fuzzy::fuzzy_match;
use oxide_ui::kit::widgets::FindActionEntry;
use oxide_ui::kit::widgets::search_popup::{
    self, SearchEvent, SearchItem, SearchOutbox, SearchPopup, SearchScope, SearchSection,
};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::analysis::Analysis;

/// Item ids: the category in the top bits, an index below.
const FILE: u64 = 1 << 60;
const SYMBOL: u64 = 2 << 60;
const ACTION: u64 = 3 << 60;
const TEXT: u64 = 4 << 60;
const OPTION: u64 = 5 << 60;
const PREFIX: u64 = 6 << 60;
const GIT: u64 = 7 << 60;
const CALC: u64 = 8 << 60;

/// A setting as Search Everywhere offers it (S23, IntelliJ's options in
/// the Actions tab): its key, title and page, and a switch's state.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionEntry {
    pub key: &'static str,
    pub title: String,
    pub page: String,
    pub on: Option<bool>,
}

/// The action choosing an option sends: `ide.option:<key>`.
pub const OPTION_PREFIX: &str = "ide.option:";

/// The `/` prefixes that pick a tab (S23), and their tabs.
const PREFIXES: [(&str, SearchScope); 7] = [
    ("/all", SearchScope::All),
    ("/classes", SearchScope::Classes),
    ("/files", SearchScope::Files),
    ("/symbols", SearchScope::Symbols),
    ("/actions", SearchScope::Actions),
    ("/text", SearchScope::Text),
    ("/git", SearchScope::Git),
];

/// The filter's menu while it's open (S23).
struct FilterMenu {
    menu: WidgetId,
    chosen: std::rc::Rc<std::cell::Cell<Option<usize>>>,
    tab: usize,
    kinds: Vec<String>,
}

/// A query's `/tab ` prefix (S23): the tab it picks and the rest; `None`
/// without one.
fn split_prefix(text: &str) -> Option<(usize, String)> {
    let t = text.trim_start();
    let (word, rest) = t.split_once(char::is_whitespace)?;
    let (_, scope) = PREFIXES
        .iter()
        .find(|(p, _)| p.eq_ignore_ascii_case(word))?;
    let tab = SearchScope::ALL.iter().position(|s| s == scope)?;
    Some((tab, rest.trim().to_string()))
}
const INDEX: u64 = (1 << 60) - 1;

/// How many of each kind the All tab shows; the other tabs show up to
/// `MAX`.
const ALL_CLASSES: usize = 6;
const ALL_FILES: usize = 8;
const ALL_SYMBOLS: usize = 8;
const ALL_ACTIONS: usize = 6;
const MAX: usize = 200;

/// LSP symbol kinds the Classes tab shows: class, enum, interface, struct.
const CLASS_KINDS: [u32; 4] = [5, 10, 11, 23];

/// What the user chose.
#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    File(PathBuf),
    /// A file and an LSP position (line, UTF-16 column).
    Position(PathBuf, u32, u32),
    /// The Git tab's (S23): a commit (its id), a branch or tag (its name).
    Commit(String),
    Branch(String),
    /// The calculator's value (S23), to copy.
    Copy(String),
}

/// A Git tab result (S23).
#[derive(Clone, Debug, PartialEq)]
enum GitHit {
    Commit(oxide_vcs::Commit),
    Ref(String, oxide_vcs::RefKind),
}

#[derive(Default)]
struct FileIndex {
    /// Relative paths, `/`-separated, sorted.
    paths: Vec<String>,
    ready: bool,
}

#[derive(Clone, Debug)]
struct FileHit {
    path: usize,
    score: i32,
    /// Matched bytes of the file name.
    ranges: Vec<Range<usize>>,
}

/// Match `query` against the index: names, or whole paths if the query
/// has a `/`. Best first, at most `limit`.
fn match_files(paths: &[String], query: &str, limit: usize) -> Vec<FileHit> {
    // Big projects: split across cores (the matcher thread waits).
    const CHUNK: usize = 16_384;
    let mut hits: Vec<FileHit> = if paths.len() > CHUNK {
        std::thread::scope(|scope| {
            let parts: Vec<_> = paths
                .chunks(CHUNK)
                .enumerate()
                .map(|(c, chunk)| {
                    scope.spawn(move || {
                        let mut h = match_chunk(chunk, query);
                        for hit in &mut h {
                            hit.path += c * CHUNK;
                        }
                        h
                    })
                })
                .collect();
            parts
                .into_iter()
                .flat_map(|p| p.join().unwrap_or_default())
                .collect()
        })
    } else {
        match_chunk(paths, query)
    };
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(paths[a.path].len().cmp(&paths[b.path].len()))
    });
    hits.truncate(limit);
    hits
}

fn match_chunk(paths: &[String], query: &str) -> Vec<FileHit> {
    let by_path = query.contains('/');
    paths
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let name_at = p.rfind('/').map_or(0, |s| s + 1);
            if by_path {
                let m = fuzzy_match(p, query)?;
                let ranges = m
                    .ranges
                    .iter()
                    .filter(|r| r.end > name_at)
                    .map(|r| r.start.max(name_at) - name_at..r.end - name_at)
                    .collect();
                Some(FileHit {
                    path: i,
                    score: m.score,
                    ranges,
                })
            } else {
                let m = fuzzy_match(&p[name_at..], query)?;
                // Shallower files win ties.
                let depth = p.matches('/').count() as i32;
                Some(FileHit {
                    path: i,
                    score: m.score * 4 - depth,
                    ranges: m.ranges,
                })
            }
        })
        .collect()
}

/// List `root`'s files, skipping `excluded` folder names and symlinked
/// folders.
pub(crate) fn walk(root: &Path, excluded: &[String]) -> Vec<String> {
    oxide_index::walk(root, excluded)
}

/// The matcher thread's queues: queries in, (generation, hits) out.
type Matcher = (Sender<(u64, String)>, Receiver<(u64, Vec<FileHit>)>);

/// The open popup and what it shows.
struct Open {
    popup: WidgetId,
    outbox: SearchOutbox,
    actions: Vec<FindActionEntry>,
    generation: u64,
    tab: usize,
    query: String,
    files: Vec<FileHit>,
    /// The open editors, for an empty query.
    recent: Vec<PathBuf>,
    symbols: Vec<(WorkspaceSymbol, Vec<Range<usize>>, i32)>,
    /// Waiting for: files from the matcher, symbols from servers.
    files_pending: bool,
    symbols_pending: bool,
    /// The check box (D-904): non-project items, disabled actions.
    everywhere: bool,
    /// The Text tab's matches, its search running (stopped by setting
    /// it), and their channel.
    text_hits: Vec<crate::find_in_files::Hit>,
    text_job: Option<TextJob>,
    /// A `/` typed without a tab's name yet (S23): the prefixes listed.
    prefixing: bool,
    /// The Git tab's results and its search on a worker (S23).
    git_hits: Vec<GitHit>,
    git_job: Option<(u64, Receiver<Vec<GitHit>>)>,
}

/// A Text tab search on a worker (D-904).
struct TextJob {
    generation: u64,
    stop: Arc<std::sync::atomic::AtomicBool>,
    rx: Receiver<Vec<crate::find_in_files::Hit>>,
}

/// How many matches the Text tab lists.
const TEXT_MAX: usize = 200;

pub struct Search {
    /// Actions' abbreviations (S21): what's typed that finds them first.
    pub abbreviations: Vec<(String, Action)>,
    /// Settings, offered with the actions (S23).
    pub options: Vec<OptionEntry>,
    /// The filter (S23): per tab, the kinds (Classes, Symbols) or file
    /// extensions (Files, Text) left out; kept between searches. Its menu
    /// while open: the menu, its choice, the tab and the rows' kinds.
    hidden: std::collections::HashMap<usize, std::collections::HashSet<String>>,
    filter_menu: Option<FilterMenu>,
    /// Open in Find Tool Window (S23): the results to show there, for the
    /// owner (`take_find_window`).
    to_find: Option<(String, Vec<crate::usages::Usage>)>,
    root: PathBuf,
    /// The project's repository, for the Git tab.
    pub vcs: Option<Arc<dyn oxide_vcs::Repository>>,
    excluded: Vec<String>,
    index: Arc<RwLock<FileIndex>>,
    /// To the matcher thread: (generation, query); back: hits.
    matcher: Option<Matcher>,
    open: Option<Open>,
    /// The index was ready the last time results were pushed.
    index_seen: bool,
    /// The project's trigram index (ADR 0012), for the Text tab.
    pub text_index: Option<oxide_index::Handle>,
    /// Wakes the UI thread when a Text search is done.
    pub wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Files' scope colours (S19), while File Colors are used in search.
    pub tint: Option<crate::scopes::FileTint>,
}

impl Search {
    /// Project files matching `query` as Go to File matches them, best
    /// first, at most `limit` (absolute paths; none until the index is
    /// ready; the first files for an empty query). For the chat's `@` lookup (D-287); runs on the caller's
    /// thread.
    pub fn file_matcher(&self) -> impl Fn(&str, usize) -> Vec<PathBuf> + 'static {
        let (index, root) = (self.index.clone(), self.root.clone());
        move |query, limit| {
            let index = index.read().unwrap();
            if !index.ready {
                return Vec::new();
            }
            // Nothing typed yet: the project's first files, so `@` alone
            // shows something with no file open.
            if query.is_empty() {
                return index
                    .paths
                    .iter()
                    .take(limit)
                    .map(|p| root.join(p))
                    .collect();
            }
            match_files(&index.paths, query, limit)
                .into_iter()
                .filter_map(|h| index.paths.get(h.path).map(|p| root.join(p)))
                .collect()
        }
    }

    pub fn new(root: PathBuf) -> Self {
        Self {
            options: Vec::new(),
            hidden: Default::default(),
            filter_menu: None,
            to_find: None,
            root,
            vcs: None,
            excluded: Vec::new(),
            index: Arc::default(),
            matcher: None,
            open: None,
            abbreviations: Vec::new(),
            index_seen: false,
            text_index: None,
            wake: None,
            tint: None,
        }
    }

    /// The project's files (absolute), once the index is ready: what
    /// Find in Files searches.
    pub fn files(&self) -> Option<Vec<PathBuf>> {
        let index = self.index.read().ok()?;
        index
            .ready
            .then(|| index.paths.iter().map(|p| self.root.join(p)).collect())
    }

    /// The file index is being built (started, not ready).
    pub fn indexing(&self) -> bool {
        self.matcher.is_some() && self.index.read().is_ok_and(|i| !i.ready)
    }

    /// Replace the file list (the project changed on disk, D-117).
    pub fn set_files(&mut self, paths: Vec<String>) {
        if let Ok(mut index) = self.index.write() {
            *index = FileIndex { paths, ready: true };
        }
    }

    pub fn set_excluded(&mut self, excluded: Vec<String>) {
        self.excluded = excluded;
    }

    /// Index the project and start the matcher (once, on the first frame).
    /// `wake` is called (on their threads) when results are ready.
    pub fn start(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if self.matcher.is_some() {
            return;
        }
        let (root, excluded, index) =
            (self.root.clone(), self.excluded.clone(), self.index.clone());
        let w = wake.clone();
        let _ = std::thread::Builder::new()
            .name("file-index".into())
            .spawn(move || {
                let paths = walk(&root, &excluded);
                *index.write().unwrap() = FileIndex { paths, ready: true };
                w();
            });
        let (tx, jobs) = channel::<(u64, String)>();
        let (done, rx) = channel();
        let (index, w) = (self.index.clone(), wake);
        let _ = std::thread::Builder::new()
            .name("file-matcher".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    // Only the latest query matters.
                    while let Ok(newer) = jobs.try_recv() {
                        job = newer;
                    }
                    let hits = match_files(&index.read().unwrap().paths, &job.1, MAX);
                    if done.send((job.0, hits)).is_err() {
                        return;
                    }
                    w();
                }
            });
        self.matcher = Some((tx, rx));
    }

    /// Open the popup on `scope`'s tab (closing one already open).
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &mut self,
        tree: &mut WidgetTree,
        scope: SearchScope,
        actions: Vec<FindActionEntry>,
        recent: Vec<PathBuf>,
        window_width: f32,
        restore_focus: Option<WidgetId>,
    ) {
        let tab = SearchScope::ALL
            .iter()
            .position(|s| *s == scope)
            .unwrap_or(0);
        // Its shortcut again, on the same tab: the check box flips
        // (IntelliJ's ⌘O twice; D-904).
        if let Some(o) = &self.open
            && tree.overlays().contains(&o.popup)
            && let Some(p) = tree.get_mut::<SearchPopup>(o.popup)
            && p.tab() == tab
            && scope != SearchScope::All
        {
            let r = p.flip_everywhere();
            tree.invalidate(r);
            return;
        }
        if let Some(o) = self.open.take() {
            tree.close_overlay(o.popup);
        }
        let outbox = SearchOutbox::default();
        let tabs = SearchScope::ALL
            .iter()
            .map(|s| s.title().to_string())
            .collect();
        let popup =
            search_popup::open(tree, tabs, tab, outbox.clone(), window_width, restore_focus);
        // The tabs the filter applies to (S23): kinds and file types.
        if let Some(p) = tree.get_mut_quiet::<SearchPopup>(popup) {
            p.filterable = SearchScope::ALL
                .iter()
                .map(|s| {
                    matches!(
                        s,
                        SearchScope::Classes
                            | SearchScope::Files
                            | SearchScope::Symbols
                            | SearchScope::Text
                    )
                })
                .collect();
        }
        self.open = Some(Open {
            popup,
            outbox,
            actions,
            generation: 0,
            tab,
            query: String::new(),
            files: Vec::new(),
            recent,
            symbols: Vec::new(),
            files_pending: false,
            symbols_pending: false,
            everywhere: false,
            text_hits: Vec::new(),
            text_job: None,
            prefixing: false,
            git_hits: Vec::new(),
            git_job: None,
        });
    }

    /// Each frame and on wake: answer queries, collect results, and return
    /// what the user chose, if anything.
    /// `open_texts` gives the open editors' text, asked only when a Text
    /// search starts.
    pub fn poll(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        open_texts: &dyn Fn(&mut WidgetTree) -> std::collections::HashMap<PathBuf, ropey::Rope>,
    ) -> Option<Chosen> {
        let o = self.open.as_mut()?;
        // Closed: by a choice, Escape or a click outside.
        if !tree.overlays().contains(&o.popup) {
            let events: Vec<_> = o.outbox.borrow_mut().drain(..).collect();
            // Open in Find Tool Window (S23): the results, for the owner.
            if events
                .iter()
                .any(|e| matches!(e, SearchEvent::ToFindWindow { .. }))
            {
                self.to_find = Some(self.results_for_find_window());
            }
            if let Some(m) = self.filter_menu.take() {
                tree.close_overlay(m.menu);
            }
            let chosen = events.into_iter().find_map(|e| match e {
                SearchEvent::Accept { id, .. } => self.chosen(id),
                _ => None,
            });
            self.open = None;
            analysis.cancel_symbols();
            return chosen;
        }
        let events: Vec<_> = o.outbox.borrow_mut().drain(..).collect();
        let mut changed = false;
        // The filter's menu (S23): a kind ticked or unticked.
        if let Some(m) = &self.filter_menu
            && let Some(i) = m.chosen.take()
        {
            if let Some(k) = m.kinds.get(i) {
                let set = self.hidden.entry(m.tab).or_default();
                if !set.remove(k) {
                    set.insert(k.clone());
                }
            }
            if let Some(m) = self.filter_menu.take() {
                tree.close_overlay(m.menu);
            }
            changed = true;
            // The query field has the keys again.
            if let Some(o) = &self.open {
                tree.set_focus(Some(o.popup));
            }
        }
        let o = self.open.as_mut()?;
        let mut asked_filter = None;
        for e in events {
            if let SearchEvent::Filter { tab, at } = e {
                asked_filter = Some((tab, at));
                continue;
            }
            if let SearchEvent::Query {
                generation,
                tab,
                text,
                everywhere,
            } = e
            {
                o.generation = generation;
                o.tab = tab;
                o.query = text.trim().to_string();
                // `/files …` and the like (S23): that tab, the rest the
                // query; a bare `/…`, the prefixes listed.
                o.prefixing = false;
                if let Some((t, rest)) = split_prefix(&text) {
                    o.tab = t;
                    o.query = rest;
                    if let Some(p) = tree.get_mut::<SearchPopup>(o.popup) {
                        let r = p.show_tab(t);
                        tree.invalidate(r);
                    }
                } else if o.query.starts_with('/') && !o.query.contains(char::is_whitespace) {
                    o.prefixing = true;
                }
                let tab = o.tab;
                o.everywhere = everywhere;
                o.files.clear();
                o.symbols.clear();
                o.text_hits.clear();
                // The Text tab: the project's text, on a worker (D-904).
                if let Some(j) = o.text_job.take() {
                    j.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                // The Git tab (S23): commits whose message or hash, and
                // branches and tags whose names, have the query.
                o.git_hits.clear();
                o.git_job = None;
                if SearchScope::ALL[tab] == SearchScope::Git
                    && !o.query.is_empty()
                    && let Some(repo) = self.vcs.clone()
                {
                    let (tx, rx) = channel();
                    let (query, wake) = (o.query.clone(), self.wake.clone());
                    let _ =
                        std::thread::Builder::new()
                            .name("search-git".into())
                            .spawn(move || {
                                let _ = tx.send(git_search(&*repo, &query));
                                if let Some(w) = wake {
                                    w();
                                }
                            });
                    o.git_job = Some((generation, rx));
                }
                if SearchScope::ALL[tab] == SearchScope::Text && !o.query.is_empty() {
                    let files: Vec<PathBuf> = {
                        let index = self.index.read().unwrap();
                        index.paths.iter().map(|p| self.root.join(p)).collect()
                    };
                    let open = open_texts(tree);
                    let (tx, rx) = channel();
                    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let (query, index, halt, wake) = (
                        o.query.clone(),
                        self.text_index.clone(),
                        stop.clone(),
                        self.wake.clone(),
                    );
                    let _ = std::thread::Builder::new()
                        .name("search-text".into())
                        .spawn(move || {
                            let hits = crate::find_in_files::text_search(
                                &query,
                                &files,
                                &open,
                                index.as_ref(),
                                TEXT_MAX,
                                &halt,
                            );
                            let _ = tx.send(hits);
                            if let Some(w) = wake {
                                w();
                            }
                        });
                    o.text_job = Some(TextJob {
                        generation,
                        stop,
                        rx,
                    });
                }
                let scope = SearchScope::ALL[tab];
                let wants_files = matches!(scope, SearchScope::All | SearchScope::Files);
                let wants_symbols = matches!(
                    scope,
                    SearchScope::All | SearchScope::Classes | SearchScope::Symbols
                );
                o.files_pending = false;
                if wants_files
                    && !o.query.is_empty()
                    && let Some((tx, _)) = &self.matcher
                {
                    let _ = tx.send((generation, o.query.clone()));
                    o.files_pending = true;
                }
                o.symbols_pending = false;
                analysis.cancel_symbols();
                if wants_symbols && !o.query.is_empty() && analysis.has_servers() {
                    analysis.workspace_symbols(&o.query, o.everywhere);
                    o.symbols_pending = true;
                }
                changed = true;
            }
        }
        // The Git tab's results (S23).
        if let Some((g, rx)) = &o.git_job
            && let Ok(hits) = rx.try_recv()
        {
            if *g == o.generation {
                o.git_hits = hits;
                changed = true;
            }
            o.git_job = None;
        }
        // Files.
        if let Some((_, rx)) = &self.matcher {
            for (generation, hits) in rx.try_iter() {
                if generation == o.generation {
                    o.files = hits;
                    o.files_pending = false;
                    changed = true;
                }
            }
        }
        // The index finished while a query was showing: match again.
        let ready = self.index.read().unwrap().ready;
        if ready && !self.index_seen {
            self.index_seen = true;
            if !o.query.is_empty()
                && let Some((tx, _)) = &self.matcher
            {
                let _ = tx.send((o.generation, o.query.clone()));
                o.files_pending = true;
            }
        }
        // The Text tab's matches.
        if let Some(j) = &o.text_job
            && let Ok(hits) = j.rx.try_recv()
        {
            if j.generation == o.generation {
                o.text_hits = hits;
                changed = true;
            }
            o.text_job = None;
        }
        // Symbols, from every server, merged. Project symbols only, like
        // IntelliJ's default; libraries' too with "include non-project
        // items" (D-904).
        for (_, _, symbols) in std::mem::take(&mut analysis.symbol_results) {
            for s in symbols {
                if !o.everywhere && !uri_to_path(&s.uri).is_some_and(|p| p.starts_with(&self.root))
                {
                    continue;
                }
                if o.symbols
                    .iter()
                    .any(|(t, _, _)| t.name == s.name && t.uri == s.uri && t.range == s.range)
                {
                    continue;
                }
                let (ranges, score) = fuzzy_match(&s.name, &o.query)
                    .map_or((Vec::new(), i32::MIN / 2), |m| (m.ranges, m.score));
                o.symbols.push((s, ranges, score));
            }
            o.symbols
                .sort_by(|a, b| b.2.cmp(&a.2).then(a.0.name.len().cmp(&b.0.name.len())));
            o.symbols_pending = false;
            changed = true;
        }
        if changed {
            self.push(tree);
        }
        if let Some((tab, at)) = asked_filter {
            self.show_filter(tree, tab, at);
        }
        None
    }

    /// The filter's menu for tab `tab` under `at` (S23): its kinds
    /// (symbols') or extensions (files'), each ticked while shown.
    fn show_filter(&mut self, tree: &mut WidgetTree, tab: usize, at: oxide_render::Rect) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        if let Some(m) = self.filter_menu.take() {
            tree.close_overlay(m.menu);
        }
        let scope = SearchScope::ALL[tab];
        let mut kinds: Vec<String> = match scope {
            SearchScope::Classes => ["Class", "Struct", "Enum", "Interface"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            SearchScope::Symbols => [
                "Class",
                "Struct",
                "Enum",
                "Interface",
                "Function",
                "Method",
                "Field",
                "Property",
                "Constant",
                "Variable",
                "Module",
                "Type parameter",
                "Other",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            // The project's file types, most files first.
            _ => {
                let index = self.index.read().unwrap();
                let mut counts: std::collections::HashMap<String, usize> = Default::default();
                for p in &index.paths {
                    *counts.entry(ext_of(p)).or_default() += 1;
                }
                let mut v: Vec<(String, usize)> = counts.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                v.into_iter().take(24).map(|(k, _)| k).collect()
            }
        };
        // Ones left out, though no file has them now: still listed.
        for k in self.hidden.get(&tab).into_iter().flatten() {
            if !kinds.contains(k) {
                kinds.push(k.clone());
            }
        }
        let hidden = self.hidden.get(&tab).cloned().unwrap_or_default();
        let rows: Vec<MenuEntry> = kinds
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let mut r = MenuRow::new(k.clone(), i);
                if !hidden.contains(k) {
                    r.icon = Some(oxide_ui::icons::actions_checked().clone());
                }
                r.into()
            })
            .collect();
        let chosen: std::rc::Rc<std::cell::Cell<Option<usize>>> = Default::default();
        let menu = ContextMenu::show(tree, rows, (at.x, at.y + at.h), chosen.clone());
        // The search's: a click in it keeps the search open.
        if let Some(o) = &self.open {
            tree.set_overlay_owner(menu, o.popup);
        }
        self.filter_menu = Some(FilterMenu {
            menu,
            chosen,
            tab,
            kinds,
        });
    }

    /// The results Open in Find Tool Window shows (S23): the tab's files,
    /// symbols or text matches, as the query found them.
    fn results_for_find_window(&self) -> (String, Vec<crate::usages::Usage>) {
        use crate::usages::Usage;
        let Some(o) = &self.open else {
            return (String::new(), Vec::new());
        };
        let scope = SearchScope::ALL[o.tab];
        let mut out = Vec::new();
        if matches!(scope, SearchScope::All | SearchScope::Files) {
            let index = self.index.read().unwrap();
            for h in &o.files {
                if let Some(p) = index.paths.get(h.path) {
                    out.push(Usage {
                        path: self.root.join(p),
                        line: 0,
                        start: 0,
                        end: 0,
                    });
                }
            }
        }
        if matches!(
            scope,
            SearchScope::All | SearchScope::Classes | SearchScope::Symbols
        ) {
            for (s, _, _) in &o.symbols {
                if scope == SearchScope::Classes && !CLASS_KINDS.contains(&s.kind) {
                    continue;
                }
                if let (Some(path), Some(r)) = (uri_to_path(&s.uri), s.range) {
                    out.push(Usage {
                        path,
                        line: r.start.line,
                        start: r.start.character,
                        end: r.end.character.max(r.start.character),
                    });
                }
            }
        }
        if scope == SearchScope::Text {
            out.extend(o.text_hits.iter().map(|h| Usage {
                path: h.path.clone(),
                line: h.line,
                start: h.start,
                end: h.end,
            }));
        }
        let hidden = self.hidden.get(&o.tab).cloned().unwrap_or_default();
        out.retain(|u| !hidden.contains(&ext_of(&u.path.to_string_lossy())));
        (format!("{}: {}", scope.title(), o.query), out)
    }

    /// Open in Find Tool Window's results (S23): its title and usages.
    pub fn take_find_window(&mut self) -> Option<(String, Vec<crate::usages::Usage>)> {
        self.to_find.take()
    }

    /// What an accepted item id stands for.
    fn chosen(&self, id: u64) -> Option<Chosen> {
        let o = self.open.as_ref()?;
        let (kind, i) = (id & !INDEX, (id & INDEX) as usize);
        match kind {
            FILE if id & RECENT != 0 => o
                .recent
                .get(i & (RECENT as usize - 1))
                .cloned()
                .map(Chosen::File),
            FILE => {
                let rel = self.index.read().unwrap().paths.get(i).cloned()?;
                Some(Chosen::File(self.root.join(rel)))
            }
            TEXT => {
                let h = o.text_hits.get(i)?;
                Some(Chosen::Position(h.path.clone(), h.line, h.start))
            }
            GIT => Some(match o.git_hits.get(i)? {
                GitHit::Commit(c) => Chosen::Commit(c.id.clone()),
                GitHit::Ref(name, _) => Chosen::Branch(name.clone()),
            }),
            CALC => crate::calc::evaluate(&o.query).map(|v| Chosen::Copy(crate::calc::show(v))),
            SYMBOL => {
                let (s, _, _) = o.symbols.get(i)?;
                let path = uri_to_path(&s.uri)?;
                Some(match s.range {
                    Some(r) => Chosen::Position(path, r.start.line, r.start.character),
                    None => Chosen::File(path),
                })
            }
            _ => None,
        }
    }

    /// Build the current tab's sections and hand them to the popup.
    fn push(&mut self, tree: &mut WidgetTree) {
        let Some(o) = &self.open else { return };
        let index = self.index.read().unwrap();
        let scope = SearchScope::ALL[o.tab];
        let limit = |n: usize| if scope == SearchScope::All { n } else { MAX };
        let mut sections = Vec::new();
        // The calculator (S23): an expression's value, first on All.
        if scope == SearchScope::All
            && let Some(v) = crate::calc::evaluate(&o.query)
        {
            sections.push(SearchSection {
                title: "Calculator".into(),
                items: vec![SearchItem {
                    id: CALC,
                    title: format!("= {}", crate::calc::show(v)),
                    detail: o.query.clone(),
                    hint: "Enter to copy".into(),
                    enabled: true,
                    ..Default::default()
                }],
            });
        }
        // The Git tab (S23): branches and tags, then commits.
        if scope == SearchScope::Git {
            let mut refs = Vec::new();
            let mut commits = Vec::new();
            for (i, h) in o.git_hits.iter().enumerate() {
                match h {
                    GitHit::Ref(name, kind) => refs.push(SearchItem {
                        id: GIT | i as u64,
                        title: name.clone(),
                        matches: fuzzy_match(name, &o.query)
                            .map(|m| m.ranges)
                            .unwrap_or_default(),
                        detail: match kind {
                            oxide_vcs::RefKind::Local => "branch",
                            oxide_vcs::RefKind::Remote => "remote branch",
                            oxide_vcs::RefKind::Tag => "tag",
                        }
                        .into(),
                        enabled: true,
                        ..Default::default()
                    }),
                    GitHit::Commit(c) => commits.push(SearchItem {
                        id: GIT | i as u64,
                        title: c.summary.clone(),
                        detail: format!("{} · {}", &c.id[..c.id.len().min(8)], c.author),
                        hint: oxide_vcs::when(c.time, oxide_ui::local_utc_offset(), now_secs()),
                        enabled: true,
                        ..Default::default()
                    }),
                }
            }
            if !refs.is_empty() {
                sections.push(SearchSection {
                    title: "Branches and Tags".into(),
                    items: refs,
                });
            }
            if !commits.is_empty() {
                sections.push(SearchSection {
                    title: "Commits".into(),
                    items: commits,
                });
            }
        }
        // What the filter leaves out on this tab (S23): kinds, extensions.
        let hidden: std::collections::HashSet<String> =
            self.hidden.get(&o.tab).cloned().unwrap_or_default();
        let hidden: std::collections::HashSet<&str> = hidden.iter().map(String::as_str).collect();
        if let Some(p) = tree.get_mut_quiet::<SearchPopup>(o.popup) {
            p.filtered = !hidden.is_empty();
        }

        // Classes and symbols.
        if matches!(
            scope,
            SearchScope::All | SearchScope::Classes | SearchScope::Symbols
        ) {
            let (classes, others): (Vec<_>, Vec<_>) = o
                .symbols
                .iter()
                .enumerate()
                .filter(|(_, (s, _, _))| !hidden.contains(kind_name(s.kind)))
                .partition(|(_, (s, _, _))| CLASS_KINDS.contains(&s.kind));
            let item =
                |(i, (s, ranges, _)): (usize, &(WorkspaceSymbol, Vec<Range<usize>>, i32))| {
                    let path = uri_to_path(&s.uri);
                    let rel = path
                        .as_deref()
                        .map(|p| match p.strip_prefix(&self.root) {
                            Ok(rel) => rel.display().to_string(),
                            // A library's (D-904): under `~` where it is.
                            Err(_) => crate::trust::display(p),
                        })
                        .unwrap_or_default();
                    let line = s
                        .range
                        .map(|r| format!(":{}", r.start.line + 1))
                        .unwrap_or_default();
                    SearchItem {
                        id: SYMBOL | i as u64,
                        title: s.name.clone(),
                        matches: ranges.clone(),
                        detail: s.container.clone().unwrap_or_default(),
                        hint: format!("{rel}{line}"),
                        badge: Some(symbol_badge(s.kind)),
                        enabled: true,
                        action: None,
                        tint: None,
                    }
                };
            let classes: Vec<SearchItem> = classes
                .into_iter()
                .take(limit(ALL_CLASSES))
                .map(item)
                .collect();
            let symbols: Vec<SearchItem> = if scope == SearchScope::Classes {
                Vec::new()
            } else if scope == SearchScope::Symbols {
                // Symbols lists everything, classes included, best first.
                o.symbols
                    .iter()
                    .enumerate()
                    .filter(|(_, (s, _, _))| !hidden.contains(kind_name(s.kind)))
                    .take(MAX)
                    .map(item)
                    .collect()
            } else {
                others.into_iter().take(ALL_SYMBOLS).map(item).collect()
            };
            if scope != SearchScope::Symbols {
                sections.push(SearchSection {
                    title: "Classes".into(),
                    items: classes,
                });
            }
            if scope != SearchScope::Classes {
                sections.push(SearchSection {
                    title: "Symbols".into(),
                    items: symbols,
                });
            }
        }

        // Files.
        if matches!(scope, SearchScope::All | SearchScope::Files) {
            let items: Vec<SearchItem> = if o.query.is_empty() {
                o.recent
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let rel = p.strip_prefix(&self.root).unwrap_or(p);
                        let mut it =
                            file_item(FILE | RECENT | i as u64, &rel.to_string_lossy(), Vec::new());
                        it.tint = self.tint.as_ref().and_then(|t| t(p)).map(Into::into);
                        it
                    })
                    .collect()
            } else {
                o.files
                    .iter()
                    .filter(|h| {
                        index
                            .paths
                            .get(h.path)
                            .is_none_or(|p| !hidden.contains(ext_of(p).as_str()))
                    })
                    .take(limit(ALL_FILES))
                    .filter_map(|h| {
                        let p = index.paths.get(h.path)?;
                        let mut it = file_item(FILE | h.path as u64, p, h.ranges.clone());
                        it.tint = self
                            .tint
                            .as_ref()
                            .and_then(|t| t(&self.root.join(p)))
                            .map(Into::into);
                        Some(it)
                    })
                    .collect()
            };
            let title = if o.query.is_empty() {
                "Recent Files"
            } else {
                "Files"
            };
            // An empty query's recent files sit first, before symbols.
            let section = SearchSection {
                title: title.into(),
                items,
            };
            if o.query.is_empty() {
                sections.insert(0, section);
            } else {
                // Files after classes (IntelliJ's order: classes, files,
                // symbols, actions).
                let at = usize::from(scope == SearchScope::All).min(sections.len());
                sections.insert(at, section);
            }
        }

        // The `/` prefixes (S23), while one's being typed.
        if o.prefixing {
            let q = o.query.to_lowercase();
            let items: Vec<SearchItem> = PREFIXES
                .iter()
                .enumerate()
                .filter(|(_, (p, _))| p.starts_with(&q))
                .map(|(i, (p, s))| SearchItem {
                    id: PREFIX | i as u64,
                    title: (*p).to_string(),
                    detail: format!("search in {}", s.title()),
                    enabled: false,
                    ..Default::default()
                })
                .collect();
            drop(index);
            let generation = o.generation;
            if let Some(p) = tree.get_mut::<SearchPopup>(o.popup)
                && let Some(r) = p.set_results(
                    generation,
                    vec![SearchSection {
                        title: "Prefixes".into(),
                        items,
                    }],
                )
            {
                tree.invalidate(r);
            }
            return;
        }

        // Actions.
        if matches!(scope, SearchScope::All | SearchScope::Actions)
            && (!o.query.is_empty() || scope == SearchScope::Actions)
        {
            let mut found: Vec<(usize, i32, Vec<Range<usize>>)> = o
                .actions
                .iter()
                .enumerate()
                // Disabled actions only with the check box (IntelliJ's
                // "Include disabled actions"; D-904).
                .filter(|(_, a)| a.enabled || o.everywhere)
                .filter_map(|(i, a)| {
                    if o.query.is_empty() {
                        return Some((i, 0, Vec::new()));
                    }
                    // An abbreviation it has, started by what's typed: first
                    // (S21).
                    let q = o.query.trim().to_lowercase();
                    if self
                        .abbreviations
                        .iter()
                        .any(|(ab, act)| *act == a.action && ab.to_lowercase().starts_with(&q))
                    {
                        return Some((i, i32::MAX, Vec::new()));
                    }
                    fuzzy_match(&a.title, &o.query).map(|m| (i, m.score, m.ranges))
                })
                .collect();
            found.sort_by(|a, b| {
                let (ea, eb) = (&o.actions[a.0], &o.actions[b.0]);
                b.1.cmp(&a.1)
                    .then(eb.enabled.cmp(&ea.enabled))
                    .then(ea.title.cmp(&eb.title))
            });
            let items = found
                .into_iter()
                .take(limit(ALL_ACTIONS))
                .map(|(i, _, ranges)| {
                    let a = &o.actions[i];
                    SearchItem {
                        id: ACTION | i as u64,
                        title: a.title.clone(),
                        matches: ranges,
                        detail: String::new(),
                        hint: a.shortcut.clone(),
                        badge: None,
                        enabled: a.enabled,
                        action: Some(a.action.clone()),
                        tint: None,
                    }
                })
                .collect();
            sections.push(SearchSection {
                title: "Actions".into(),
                items,
            });
            // Settings as options (S23): a switch's state at the right,
            // chosen it flips; any other opens its page.
            if !o.query.is_empty() {
                let mut opts: Vec<(usize, i32, Vec<Range<usize>>)> = self
                    .options
                    .iter()
                    .enumerate()
                    .filter_map(|(i, op)| {
                        fuzzy_match(&op.title, &o.query).map(|m| (i, m.score, m.ranges))
                    })
                    .collect();
                opts.sort_by_key(|o| std::cmp::Reverse(o.1));
                let items: Vec<SearchItem> = opts
                    .into_iter()
                    .take(limit(ALL_ACTIONS))
                    .map(|(i, _, ranges)| {
                        let op = &self.options[i];
                        SearchItem {
                            id: OPTION | i as u64,
                            title: op.title.clone(),
                            matches: ranges,
                            detail: op.page.clone(),
                            hint: match op.on {
                                Some(true) => "ON".into(),
                                Some(false) => "OFF".into(),
                                None => String::new(),
                            },
                            badge: None,
                            enabled: true,
                            action: Some(Action(format!("{OPTION_PREFIX}{}", op.key).into())),
                            tint: None,
                        }
                    })
                    .collect();
                if !items.is_empty() {
                    sections.push(SearchSection {
                        title: "Options".into(),
                        items,
                    });
                }
            }
        }

        // Text: each match's line, the file and line at the right.
        if scope == SearchScope::Text {
            // A line once, every match in it highlighted (its first
            // match is where choosing it goes).
            let mut items: Vec<SearchItem> = Vec::new();
            let mut last: Option<(&Path, u32)> = None;
            for (i, h) in o.text_hits.iter().enumerate() {
                if hidden.contains(ext_of(&h.path.to_string_lossy()).as_str()) {
                    continue;
                }
                if last == Some((h.path.as_path(), h.line))
                    && let Some(prev) = items.last_mut()
                    && prev.title == h.text
                {
                    prev.matches.push(h.in_text.clone());
                    continue;
                }
                last = Some((h.path.as_path(), h.line));
                let rel = h.path.strip_prefix(&self.root).unwrap_or(&h.path);
                let name = rel.to_string_lossy();
                items.push(SearchItem {
                    id: TEXT | i as u64,
                    title: h.text.clone(),
                    matches: vec![h.in_text.clone()],
                    detail: String::new(),
                    hint: format!("{name}:{}", h.line + 1),
                    badge: Some(file_badge(&name)),
                    enabled: true,
                    action: None,
                    tint: None,
                });
            }
            sections.push(SearchSection {
                title: "Text".into(),
                items,
            });
        }

        let waiting = o.files_pending || o.symbols_pending || o.text_job.is_some() || !index.ready;
        let empty_text = if o.query.is_empty() {
            match scope {
                SearchScope::Classes | SearchScope::Symbols | SearchScope::Text => {
                    "Type to search".to_string()
                }
                _ => "No recent files".to_string(),
            }
        } else if waiting {
            "Searching…".to_string()
        } else {
            "Nothing found".to_string()
        };
        let (popup, generation) = (o.popup, o.generation);
        drop(index);
        if let Some(p) = tree.get_mut_quiet::<SearchPopup>(popup) {
            p.empty_text = empty_text;
            if let Some(r) = p.set_results(generation, sections) {
                tree.invalidate(r);
            }
        }
    }
}

/// Recent files carry this bit (indexes into the open editors).
const RECENT: u64 = 1 << 59;

fn file_item(id: u64, rel: &str, ranges: Vec<Range<usize>>) -> SearchItem {
    let (dir, name) = match rel.rfind('/') {
        Some(i) => (&rel[..i], &rel[i + 1..]),
        None => ("", rel),
    };
    SearchItem {
        id,
        title: name.to_string(),
        matches: ranges,
        detail: dir.to_string(),
        hint: String::new(),
        badge: Some(file_badge(name)),
        enabled: true,
        action: None,
        tint: None,
    }
}

/// A badge for a file: its extension's first letter.
fn file_badge(name: &str) -> (char, Color) {
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    let c = ext.chars().next().map_or('·', |c| c.to_ascii_uppercase());
    (c, theme::DIRECTORY.get())
}

/// A badge for an LSP symbol kind.
/// The Git tab's search (S23), on a worker: branches and tags whose names
/// have `query` (any case), then up to 50 commits whose message has it or
/// whose hash starts with it.
fn git_search(repo: &dyn oxide_vcs::Repository, query: &str) -> Vec<GitHit> {
    let mut out = Vec::new();
    let q = query.to_lowercase();
    if let Ok(refs) = repo.refs() {
        out.extend(
            refs.into_iter()
                .filter(|r| r.name.to_lowercase().contains(&q))
                .take(30)
                .map(|r| GitHit::Ref(r.name, r.kind)),
        );
    }
    let lq = oxide_vcs::LogQuery {
        text: query.to_string(),
        ..Default::default()
    };
    if let Ok(commits) = repo.search(&lq, 50) {
        out.extend(commits.into_iter().map(GitHit::Commit));
    }
    out
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A file's extension as the filter names it (S23).
fn ext_of(path: &str) -> String {
    Path::new(path).extension().map_or_else(
        || "(no extension)".to_string(),
        |e| e.to_string_lossy().to_lowercase(),
    )
}

/// An LSP symbol kind's name, as the filter lists it (S23).
fn kind_name(kind: u32) -> &'static str {
    match kind {
        2 => "Module",
        3 => "Namespace",
        4 => "Package",
        5 => "Class",
        6 => "Method",
        7 => "Property",
        8 => "Field",
        9 => "Constructor",
        10 => "Enum",
        11 => "Interface",
        12 => "Function",
        13 => "Variable",
        14 => "Constant",
        22 => "Enum member",
        23 => "Struct",
        26 => "Type parameter",
        _ => "Other",
    }
}

fn symbol_badge(kind: u32) -> (char, Color) {
    match kind {
        5 | 23 => ('C', theme::syntax_fg("type")),
        10 => ('E', theme::syntax_fg("type")),
        11 => ('I', theme::syntax_fg("type")),
        26 => ('T', theme::syntax_fg("type")),
        6 | 9 => ('m', theme::syntax_fg("function")),
        12 => ('f', theme::syntax_fg("function")),
        14 | 22 => ('c', theme::syntax_fg("constant")),
        7 | 8 | 13 => ('v', theme::syntax_fg("constant")),
        2..=4 => ('M', theme::DIRECTORY.get()),
        _ => ('·', theme::TEXT_MUTED.get()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Vec<String> {
        [
            "README.md",
            "crates/x/src/state.rs",
            "src/main.rs",
            "src/models.rs",
            "src/routes/mod.rs",
            "src/routes/todos.rs",
            "src/state.rs",
            "tests/api.rs",
        ]
        .map(String::from)
        .to_vec()
    }

    fn names(hits: &[FileHit]) -> Vec<String> {
        let p = paths();
        hits.iter().map(|h| p[h.path].clone()).collect()
    }

    #[test]
    fn matches_file_names_and_paths() {
        let p = paths();
        let hits = match_files(&p, "todos", 10);
        assert_eq!(names(&hits), ["src/routes/todos.rs"]);
        assert_eq!(hits[0].ranges, vec![0..5], "ranges in the file name");
        // Names only, unless the query has a slash.
        assert!(match_files(&p, "srcmain", 10).is_empty());
        let hits = match_files(&p, "routes/mod", 10);
        assert_eq!(names(&hits)[0], "src/routes/mod.rs");
        assert_eq!(hits[0].ranges, vec![0..3]);
        // Shorter names win ties; for the same name, shallower files.
        assert_eq!(names(&match_files(&p, "mo", 10))[0], "src/routes/mod.rs");
        assert_eq!(
            names(&match_files(&p, "state", 10)),
            ["src/state.rs", "crates/x/src/state.rs"]
        );
    }

    /// The whole flow: open on Files, type, results arrive from the
    /// threads, Enter chooses.
    /// Settings as options (S23): found by title with the actions, a
    /// switch's state at the right, choosing one sends its action; `/`
    /// lists the prefixes and `/actions …` picks that tab.
    #[test]
    fn options_and_prefixes() {
        use oxide_ui::kit::widgets::Panel;
        use winit::event::Ime;
        assert_eq!(split_prefix("/files todo"), Some((2, "todo".into())));
        assert_eq!(
            split_prefix("/Actions  line numbers "),
            Some((4, "line numbers".into()))
        );
        assert_eq!(split_prefix("/nope x"), None);
        assert_eq!(split_prefix("todo"), None);
        let mut search = Search::new(std::env::temp_dir());
        search.options = vec![
            OptionEntry {
                key: "editor.line_numbers",
                title: "Show line numbers".into(),
                page: "Editor ▸ General".into(),
                on: Some(true),
            },
            OptionEntry {
                key: "editor.font.size",
                title: "Font size".into(),
                page: "Editor ▸ Font".into(),
                on: None,
            },
        ];
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let mut analysis = Analysis::new(Vec::new());
        let none = |_: &mut WidgetTree| std::collections::HashMap::new();
        search.open(
            &mut tree,
            SearchScope::All,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        let popup = search.open.as_ref().unwrap().popup;
        let titles = |tree: &mut WidgetTree| -> Vec<String> {
            tree.get_mut_quiet::<SearchPopup>(popup)
                .unwrap()
                .item_titles()
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit("/".into())));
        search.poll(&mut tree, &mut analysis, &none);
        assert!(titles(&mut tree).contains(&"/files".to_string()));
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit(
            "actions line num".into(),
        )));
        search.poll(&mut tree, &mut analysis, &none);
        assert_eq!(titles(&mut tree), ["Show line numbers"]);
        assert_eq!(
            tree.get_mut_quiet::<SearchPopup>(popup).unwrap().tab(),
            4,
            "the Actions tab"
        );
        let o = search.open.as_ref().unwrap();
        assert_eq!(o.query, "line num");
        let _ = search.chosen(OPTION);
    }

    /// The filter (S23): an extension ticked off leaves its files out
    /// (its menu lists the project's types); Open in Find Tool Window
    /// hands the results over.
    #[test]
    fn filters_and_opens_in_the_find_window() {
        use oxide_ui::kit::widgets::Panel;
        use std::time::{Duration, Instant};
        use winit::event::Ime;
        let dir = std::env::temp_dir().join(format!("oxide-search-f-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["todo.rs", "todo.md", "todos.toml"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let mut search = Search::new(dir.clone());
        search.start(Arc::new(|| {}));
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let mut analysis = Analysis::new(Vec::new());
        let none = |_: &mut WidgetTree| std::collections::HashMap::new();
        search.open(
            &mut tree,
            SearchScope::Files,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit("todo".into())));
        let popup = search.open.as_ref().unwrap().popup;
        let titles = |tree: &mut WidgetTree| -> Vec<String> {
            tree.get_mut_quiet::<SearchPopup>(popup)
                .unwrap()
                .item_titles()
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while titles(&mut tree).len() < 3 && Instant::now() < deadline {
            search.poll(&mut tree, &mut analysis, &none);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(titles(&mut tree).len(), 3);
        // The filter's menu: the project's types; md ticked off.
        let o = search.open.as_ref().unwrap();
        o.outbox.borrow_mut().push(SearchEvent::Filter {
            tab: 2,
            at: oxide_render::Rect::new(0.0, 0.0, 10.0, 10.0),
        });
        search.poll(&mut tree, &mut analysis, &none);
        let m = search.filter_menu.as_ref().unwrap();
        let menu = m.menu;
        let md = m.kinds.iter().position(|k| k == "md").unwrap();
        m.chosen.set(Some(md));
        search.poll(&mut tree, &mut analysis, &none);
        assert!(!tree.overlays().contains(&menu), "the menu closed");
        assert!(tree.overlays().contains(&popup), "the search stayed");
        let t = titles(&mut tree);
        assert!(!t.iter().any(|t| t.ends_with(".md")), "{t:?}");
        assert_eq!(t.len(), 2);
        assert!(tree.get_mut_quiet::<SearchPopup>(popup).unwrap().filtered);
        // Open in Find Tool Window.
        search
            .open
            .as_ref()
            .unwrap()
            .outbox
            .borrow_mut()
            .push(SearchEvent::ToFindWindow { tab: 2 });
        tree.close_overlay(popup);
        search.poll(&mut tree, &mut analysis, &none);
        let (title, found) = search.take_find_window().unwrap();
        assert_eq!(title, "Files: todo");
        assert_eq!(found.len(), 2, "the filtered ones left out");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Git tab (S23): branches and commits with the query, a commit
    /// chosen; the calculator's value on All, chosen to copy.
    #[test]
    fn the_git_tab_and_the_calculator() {
        use oxide_ui::kit::actions;
        use oxide_ui::kit::widgets::Panel;
        use std::time::{Duration, Instant};
        use winit::event::Ime;
        let dir = std::env::temp_dir().join(format!("oxide-search-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| oxide_git::cli::git(&dir, args).unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "Fix the parser"]);
        git(&["branch", "parser-rework"]);
        let mut search = Search::new(dir.clone());
        search.vcs = oxide_git::Repo::discover(&dir).map(|r| Arc::new(r) as _);
        search.start(Arc::new(|| {}));
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let mut analysis = Analysis::new(Vec::new());
        let none = |_: &mut WidgetTree| std::collections::HashMap::new();
        search.open(
            &mut tree,
            SearchScope::Git,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit("parser".into())));
        let popup = search.open.as_ref().unwrap().popup;
        let titles = |tree: &mut WidgetTree| -> Vec<String> {
            tree.get_mut_quiet::<SearchPopup>(popup)
                .unwrap()
                .item_titles()
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while titles(&mut tree).len() < 2 && Instant::now() < deadline {
            search.poll(&mut tree, &mut analysis, &none);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(titles(&mut tree), ["parser-rework", "Fix the parser"]);
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        let head = git(&["rev-parse", "HEAD"]).trim().to_string();
        assert_eq!(
            search.poll(&mut tree, &mut analysis, &none),
            Some(Chosen::Commit(head))
        );
        // The calculator.
        search.open(
            &mut tree,
            SearchScope::All,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit("2 + 3 * 4".into())));
        let popup = search.open.as_ref().unwrap().popup;
        search.poll(&mut tree, &mut analysis, &none);
        let t: Vec<String> = tree
            .get_mut_quiet::<SearchPopup>(popup)
            .unwrap()
            .item_titles()
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(t.first().map(String::as_str), Some("= 14"));
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(
            search.poll(&mut tree, &mut analysis, &none),
            Some(Chosen::Copy("14".into()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_and_opens_a_file() {
        use oxide_ui::kit::actions;
        use oxide_ui::kit::widgets::Panel;
        use std::time::{Duration, Instant};
        use winit::event::Ime;

        let dir = std::env::temp_dir().join(format!("oxide-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/routes")).unwrap();
        for f in [
            "src/main.rs",
            "src/routes/todos.rs",
            "src/state.rs",
            "out/todos.rs",
        ] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        let mut search = Search::new(dir.clone());
        search.set_excluded(vec!["out".into()]);
        search.start(Arc::new(|| {}));
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let mut analysis = Analysis::new(Vec::new());
        let none = |_: &mut WidgetTree| std::collections::HashMap::new();
        search.open(
            &mut tree,
            SearchScope::Files,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit("todo".into())));
        let popup = search.open.as_ref().unwrap().popup;
        let deadline = Instant::now() + Duration::from_secs(5);
        let titles = loop {
            assert!(search.poll(&mut tree, &mut analysis, &none).is_none());
            let p = tree.get_mut_quiet::<SearchPopup>(popup).unwrap();
            let t: Vec<String> = p.item_titles().iter().map(|s| s.to_string()).collect();
            if !t.is_empty() || Instant::now() > deadline {
                break t;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(titles, ["todos.rs"], "the excluded copy is left out");
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(
            search.poll(&mut tree, &mut analysis, &none),
            Some(Chosen::File(dir.join("src/routes/todos.rs")))
        );
        assert!(search.open.is_none());
        // The Text tab (D-904): a line holding the text, chosen at the
        // match.
        std::fs::write(
            dir.join("src/state.rs"),
            "struct State;\nfn todo_count() {}\n",
        )
        .unwrap();
        search.open(
            &mut tree,
            SearchScope::Text,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.key_event(&oxide_ui::kit::Event::Ime(Ime::Commit("TODO_c".into())));
        let popup = search.open.as_ref().unwrap().popup;
        let deadline = Instant::now() + Duration::from_secs(5);
        let titles = loop {
            assert!(search.poll(&mut tree, &mut analysis, &none).is_none());
            let p = tree.get_mut_quiet::<SearchPopup>(popup).unwrap();
            let t: Vec<String> = p.item_titles().iter().map(|s| s.to_string()).collect();
            if !t.is_empty() || Instant::now() > deadline {
                break t;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(titles, ["fn todo_count() {}"], "any case");
        // Its shortcut again: the check box, not another popup.
        search.open(
            &mut tree,
            SearchScope::Text,
            Vec::new(),
            Vec::new(),
            1200.0,
            None,
        );
        assert_eq!(search.open.as_ref().unwrap().popup, popup);
        assert!(
            tree.get_mut_quiet::<SearchPopup>(popup)
                .unwrap()
                .everywhere()
        );
        tree.perform_action(&actions::INSERT_NEWLINE);
        let chosen = loop {
            if let Some(c) = search.poll(&mut tree, &mut analysis, &none) {
                break Some(c);
            }
            if Instant::now() > deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            chosen,
            Some(Chosen::Position(dir.join("src/state.rs"), 1, 3))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// File matching on the matcher thread, for a big project.
    #[test]
    fn measure_file_matching() {
        let paths: Vec<String> = (0..100_000)
            .map(|i| {
                format!(
                    "crates/crate_{}/src/module_{}/file_name_{i}.rs",
                    i % 500,
                    i % 37
                )
            })
            .collect();
        for q in ["fn12", "file_name_9999", "module_3/fil", "zzz"] {
            let t = std::time::Instant::now();
            let hits = match_files(&paths, q, MAX);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            eprintln!("100k paths, {q:?}: {} hits in {ms:.1} ms", hits.len());
            if !cfg!(debug_assertions) {
                assert!(ms < 60.0, "{ms} ms");
            }
        }
    }

    #[test]
    fn walks_the_tree_without_excluded_folders() {
        let dir = std::env::temp_dir().join(format!("oxide-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/a")).unwrap();
        std::fs::create_dir_all(dir.join("out/x")).unwrap();
        std::fs::write(dir.join("src/a/b.rs"), "").unwrap();
        std::fs::write(dir.join("README.md"), "").unwrap();
        std::fs::write(dir.join("out/x/big.bin"), "").unwrap();
        let found = walk(&dir, &["out".to_string()]);
        assert_eq!(found, ["README.md", "src/a/b.rs"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
