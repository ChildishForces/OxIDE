//! Code coverage (S14), IntelliJ's: Run with Coverage runs a configuration
//! the way its type says (a language's tooling writes an LCOV report, the
//! format coverage tools share), and the result is a **suite**: kept with
//! the project until deleted, shown (one, or several merged) as bars in
//! the editors' gutters (covered, partly covered, not covered; a line's
//! hits as its tooltip) and in the **Coverage** tool window, a tree of the
//! project's folders and files with their lines' and functions' coverage.
//! Show Coverage Data (⌥⌘F6) chooses the suites shown, hides coverage,
//! imports a report made elsewhere, or deletes suites.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;

use oxide_editor::Coverage as Mark;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Size, Style};
use oxide_ui::kit::widgets::{IconBar, Panel};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::tree::{FileTree, Node, TreeView};
use serde_json::{Value, json};

use crate::{Anchor, ToolWindow};

/// The tool window's id (`toolwindow.coverage`).
pub const ID: &str = "coverage";

/// Run ▸ Run with Coverage, and Show Coverage Data (⌥⌘F6), Hide Coverage.
pub const RUN_WITH_COVERAGE: Action = Action::new("run.runWithCoverage");
pub const SHOW_DATA: Action = Action::new("coverage.showData");
pub const HIDE: Action = Action::new("coverage.hide");

/// The tool window's buttons.
const BUTTON_DATA: usize = 0;
const BUTTON_HIDE: usize = 1;
const BUTTON_EXPAND: usize = 2;
const BUTTON_COLLAPSE: usize = 3;
/// The empty state's links: Run with Coverage and the help page (Show
/// Coverage Data is `BUTTON_DATA`'s).
const LINK_RUN: usize = 100;
const LINK_HELP: usize = 101;

/// A file's coverage: each line's hits and branches (how many, how many
/// taken), and its functions (how many, how many run).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileCoverage {
    pub path: PathBuf,
    /// By 0-based line.
    pub lines: BTreeMap<usize, Line>,
    pub functions: (u32, u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub hits: u64,
    pub branches: u32,
    pub taken: u32,
}

/// Lines covered and in all, and functions run and in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub lines: (u32, u32),
    pub functions: (u32, u32),
}

impl Counts {
    fn add(&mut self, o: Counts) {
        self.lines.0 += o.lines.0;
        self.lines.1 += o.lines.1;
        self.functions.0 += o.functions.0;
        self.functions.1 += o.functions.1;
    }

    /// `85% lines (17/20), 100% functions (3/3)`.
    pub fn text(&self) -> String {
        self.columns().join(", ")
    }

    /// The tool window's columns, as IntelliJ's: lines, then functions.
    pub fn columns(&self) -> Vec<String> {
        let pct = |(a, b): (u32, u32)| {
            if b == 0 {
                100
            } else {
                (a as u64 * 100 / b as u64) as u32
            }
        };
        vec![
            format!(
                "{}% lines ({}/{})",
                pct(self.lines),
                self.lines.0,
                self.lines.1
            ),
            format!(
                "{}% functions ({}/{})",
                pct(self.functions),
                self.functions.0,
                self.functions.1
            ),
        ]
    }
}

impl FileCoverage {
    pub fn counts(&self) -> Counts {
        Counts {
            lines: (
                self.lines.values().filter(|l| l.hits > 0).count() as u32,
                self.lines.len() as u32,
            ),
            functions: self.functions,
        }
    }

    /// Each line's mark, as the gutter shows it.
    pub fn marks(&self) -> impl Iterator<Item = (usize, Mark, u64)> + '_ {
        self.lines.iter().map(|(l, c)| {
            let mark = if c.hits == 0 {
                Mark::None
            } else if c.taken < c.branches {
                Mark::Partial
            } else {
                Mark::Full
            };
            (*l, mark, c.hits)
        })
    }
}

/// An LCOV report's files (`SF`, `DA`, `BRDA`, `FNF`/`FNH`; others
/// skipped), their paths as written (relative ones under `root`).
pub fn parse_lcov(text: &str, root: &Path) -> Vec<FileCoverage> {
    let mut out = Vec::new();
    let mut file: Option<FileCoverage> = None;
    for line in text.lines() {
        let line = line.trim();
        let (tag, rest) = line.split_once(':').unwrap_or((line, ""));
        match tag {
            "SF" => {
                let p = PathBuf::from(rest);
                file = Some(FileCoverage {
                    path: if p.is_absolute() { p } else { root.join(p) },
                    ..Default::default()
                });
            }
            "DA" => {
                let mut parts = rest.split(',');
                if let (Some(f), Some(n), Some(h)) = (file.as_mut(), parts.next(), parts.next())
                    && let (Ok(n), Ok(h)) = (n.parse::<usize>(), h.trim().parse::<u64>())
                    && n > 0
                {
                    f.lines.entry(n - 1).or_default().hits += h;
                }
            }
            // BRDA:line,block,branch,taken ("-" never reached).
            "BRDA" => {
                let parts: Vec<&str> = rest.split(',').collect();
                if let (Some(f), Some(n)) = (
                    file.as_mut(),
                    parts.first().and_then(|n| n.parse::<usize>().ok()),
                ) && n > 0
                {
                    let l = f.lines.entry(n - 1).or_default();
                    l.branches += 1;
                    if parts
                        .get(3)
                        .and_then(|t| t.parse::<u64>().ok())
                        .is_some_and(|t| t > 0)
                    {
                        l.taken += 1;
                    }
                }
            }
            "FNF" => {
                if let Some(f) = file.as_mut() {
                    f.functions.1 = rest.parse().unwrap_or(0);
                }
            }
            "FNH" => {
                if let Some(f) = file.as_mut() {
                    f.functions.0 = rest.parse().unwrap_or(0);
                }
            }
            "end_of_record" => {
                if let Some(f) = file.take() {
                    out.push(f);
                }
            }
            _ => {}
        }
    }
    out.extend(file);
    out
}

/// A coverage run's result: its configuration's name, when it ran (Unix
/// seconds), its report, and its files once read.
#[derive(Clone, Debug, PartialEq)]
pub struct Suite {
    pub name: String,
    pub time: u64,
    pub report: PathBuf,
    pub files: Option<Vec<FileCoverage>>,
}

impl Suite {
    /// When it ran, as IntelliJ's lists say it (`Today 14:02`), for the
    /// suites' list.
    pub fn when(&self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_secs() as i64);
        oxide_git::when(self.time as i64, oxide_ui::local_utc_offset(), now)
    }
}

/// A file or folder of the tree: where it opens, and its counts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Entry {
    path: PathBuf,
    is_file: bool,
    counts: Counts,
    /// Where a file opens: its first line not covered, else its first.
    first_uncovered: usize,
}

/// The coverage suites and what's shown.
#[derive(Default)]
pub struct Coverage {
    pub suites: Vec<Suite>,
    /// The suites shown (merged), by index.
    pub shown: Vec<usize>,
    /// A run with coverage going: its configuration and report.
    pub pending: Option<(String, PathBuf)>,
    /// Reports being read on a worker: their suites' indices.
    reading: Vec<(usize, Receiver<Vec<FileCoverage>>)>,
    /// The shown suites' marks by file, merged (hits added), and a count
    /// of changes to them (editors take the marks when it changes).
    merged: HashMap<PathBuf, HashMap<usize, (Mark, u64)>>,
    pub generation: u64,
    entries: Vec<Entry>,
    /// The tool window's tree and toolbar, its clicks, and each node's
    /// target.
    view: Rc<Cell<Option<WidgetId>>>,
    clicks: Rc<RefCell<Vec<usize>>>,
    targets: Rc<RefCell<Vec<(PathBuf, usize)>>>,
    dirty: bool,
    /// The workbench should show Show Coverage Data's list.
    pub show_data_wanted: bool,
    /// The empty state's links clicked: Run with Coverage, the help page.
    pub run_wanted: bool,
    pub help_wanted: bool,
    /// How to get coverage, over the window while none is shown.
    empty: Rc<Cell<Option<WidgetId>>>,
}

impl Coverage {
    pub fn action() -> Action {
        Action(format!("toolwindow.{ID}").into())
    }

    /// Whether any suite is shown (else the window is unavailable).
    pub fn showing(&self) -> bool {
        !self.shown.is_empty()
    }

    /// The Coverage tool window (bottom, as IntelliJ's).
    pub fn tool_window(&self) -> ToolWindow {
        let (view_cell, clicks, targets) =
            (self.view.clone(), self.clicks.clone(), self.targets.clone());
        let empty_cell = self.empty.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: ID.into(),
            title: "Coverage".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_coverage().clone()),
            stripe_label: "Cv".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                // A hairline under the header, and one after the toolbar,
                // as the other bottom windows' (Problems').
                let column = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    size: Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::percent(1.0),
                    },
                    min_size: Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                crate::build::hairline(tree, column, false);
                let row = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_grow: 1.0,
                        size: Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::percent(1.0),
                        },
                        min_size: Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                let side = tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                let c = clicks.clone();
                tree.add_child(
                    side,
                    IconBar::new(vec![
                        (
                            oxide_ui::icons::run_with_coverage().clone(),
                            "Show Coverage Data…  ⌥⌘F6".into(),
                        ),
                        (oxide_ui::icons::run_stop().clone(), "Hide Coverage".into()),
                        (
                            oxide_ui::icons::general_expand_all().clone(),
                            "Expand All".into(),
                        ),
                        (
                            oxide_ui::icons::general_collapse_all().clone(),
                            "Collapse All".into(),
                        ),
                    ])
                    .vertical()
                    .groups(&[2, 2])
                    .on_click(move |_, i| c.borrow_mut().push(i)),
                );
                crate::build::hairline(tree, row, true);
                let (t, handle) = (targets.clone(), wb.clone());
                let view = TreeView::new(empty_tree())
                    .expanding()
                    .on_open_node(move |_, n| {
                        if let Some((path, line)) = t.borrow().get(n as usize)
                            && !path.as_os_str().is_empty()
                        {
                            handle.open_at(path.clone(), (*line as u32, 0));
                        }
                    });
                let host = tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_size: Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                view_cell.set(Some(tree.add_child(host, view)));
                let hints = empty_state(tree, &clicks);
                empty_cell.set(Some(crate::empty_state(tree, host, hints)));
                column
            }),
        }
    }

    /// The empty state, once built.
    #[cfg(test)]
    pub fn empty_state(&self) -> Option<WidgetId> {
        self.empty.get()
    }

    // ── Suites ──────────────────────────────────────────────────────────

    /// Where a project's suites are kept: their reports and the list.
    pub fn folder(root: &Path) -> Option<PathBuf> {
        crate::state::project_dir(root).map(|d| d.join("coverage"))
    }

    /// The suites kept for the project (their reports read when shown).
    pub fn load(&mut self, root: &Path) {
        let Some(dir) = Self::folder(root) else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(dir.join("suites.json")) else {
            return;
        };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        self.suites = v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                Some(Suite {
                    name: s["name"].as_str()?.to_string(),
                    time: s["time"].as_u64().unwrap_or(0),
                    report: PathBuf::from(s["report"].as_str()?),
                    files: None,
                })
            })
            .filter(|s| s.report.is_file())
            .collect();
    }

    fn save(&self, root: &Path) {
        let Some(dir) = Self::folder(root) else {
            return;
        };
        let list: Vec<Value> = self
            .suites
            .iter()
            .map(|s| json!({ "name": s.name, "time": s.time, "report": s.report }))
            .collect();
        let _ = std::fs::create_dir_all(&dir);
        let tmp = dir.join("suites.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&list).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(tmp, dir.join("suites.json"));
        }
    }

    /// A report for a run of `name` to write to (in the project's data).
    pub fn report_for(root: &Path, name: &str) -> Option<PathBuf> {
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        Some(Self::folder(root)?.join(format!("{safe}-{secs}.lcov")))
    }

    /// A report came (a run's, or one imported): a new suite, read on a
    /// worker and shown alone when read, as IntelliJ shows a run's.
    pub fn add_suite(
        &mut self,
        root: &Path,
        name: String,
        report: PathBuf,
        waker: Option<&oxide_ui::Waker>,
    ) {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.suites.insert(
            0,
            Suite {
                name,
                time,
                report,
                files: None,
            },
        );
        // Earlier indices move down one.
        for i in &mut self.shown {
            *i += 1;
        }
        for (i, _) in &mut self.reading {
            *i += 1;
        }
        self.save(root);
        self.show(root, &[0], waker);
    }

    /// Show these suites (merged); read any not read yet first.
    pub fn show(&mut self, root: &Path, which: &[usize], waker: Option<&oxide_ui::Waker>) {
        self.shown = which
            .iter()
            .copied()
            .filter(|&i| i < self.suites.len())
            .collect();
        for &i in &self.shown {
            if self.suites[i].files.is_none() && !self.reading.iter().any(|(j, _)| *j == i) {
                let (tx, rx) = std::sync::mpsc::channel();
                let (report, root) = (self.suites[i].report.clone(), root.to_path_buf());
                let w = waker.cloned();
                let _ = std::thread::Builder::new()
                    .name("coverage-read".into())
                    .spawn(move || {
                        // A tool that writes into a folder (S25: Jest's,
                        // Vitest's, Bun's): its `lcov.info`.
                        let file = if report.is_dir() {
                            report.join("lcov.info")
                        } else {
                            report.clone()
                        };
                        let text = std::fs::read_to_string(&file).unwrap_or_default();
                        let _ = tx.send(parse_lcov(&text, &root));
                        if let Some(w) = w {
                            w.wake();
                        }
                    });
                self.reading.push((i, rx));
            }
        }
        self.merge(root);
    }

    /// Hide coverage: no suite shown.
    pub fn hide(&mut self, root: &Path) {
        self.shown.clear();
        self.merge(root);
    }

    /// Delete these suites and their reports.
    pub fn delete(&mut self, root: &Path, which: &[usize]) {
        let mut which = which.to_vec();
        which.sort_unstable();
        which.dedup();
        for &i in which.iter().rev() {
            if i < self.suites.len() {
                let s = self.suites.remove(i);
                let _ = std::fs::remove_file(&s.report);
            }
        }
        let gone = |i: usize| which.iter().filter(|&&w| w < i).count();
        self.shown = self
            .shown
            .iter()
            .filter(|i| !which.contains(i))
            .map(|&i| i - gone(i))
            .collect();
        self.reading.retain(|(i, _)| !which.contains(i));
        for (i, _) in &mut self.reading {
            *i -= gone(*i);
        }
        self.save(root);
        self.merge(root);
    }

    /// The shown suites' files merged: each line's hits added up (a line
    /// covered in any is covered), each file's functions the most run.
    fn merge(&mut self, root: &Path) {
        let mut files: BTreeMap<PathBuf, FileCoverage> = BTreeMap::new();
        for &i in &self.shown {
            for f in self.suites[i].files.iter().flatten() {
                let m = files.entry(f.path.clone()).or_insert_with(|| FileCoverage {
                    path: f.path.clone(),
                    ..Default::default()
                });
                for (l, c) in &f.lines {
                    let e = m.lines.entry(*l).or_default();
                    e.hits += c.hits;
                    e.branches = e.branches.max(c.branches);
                    e.taken = e.taken.max(c.taken);
                }
                m.functions = (
                    m.functions.0.max(f.functions.0),
                    m.functions.1.max(f.functions.1),
                );
            }
        }
        self.merged = files
            .values()
            .map(|f| {
                (
                    f.path.clone(),
                    f.marks().map(|(l, m, h)| (l, (m, h))).collect(),
                )
            })
            .collect();
        self.entries = entries(root, files.values());
        self.generation += 1;
        self.dirty = true;
    }

    /// A file's lines' marks, as shown.
    pub fn marks(&self, path: &Path) -> HashMap<usize, (Mark, u64)> {
        self.merged.get(path).cloned().unwrap_or_default()
    }

    /// Each frame: reports read; the toolbar's clicks; the tree, if it
    /// changed.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        root: &Path,
        icon: &dyn Fn(&Path) -> oxide_render::Icon,
    ) {
        let mut done = Vec::new();
        self.reading.retain(|(i, rx)| match rx.try_recv() {
            Ok(files) => {
                done.push((*i, files));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        if !done.is_empty() {
            for (i, files) in done {
                if let Some(s) = self.suites.get_mut(i) {
                    s.files = Some(files);
                }
            }
            self.merge(root);
        }
        let clicks = std::mem::take(&mut *self.clicks.borrow_mut());
        for c in clicks {
            match c {
                BUTTON_DATA => self.show_data_wanted = true,
                BUTTON_HIDE => self.hide(root),
                LINK_RUN => self.run_wanted = true,
                LINK_HELP => self.help_wanted = true,
                BUTTON_EXPAND | BUTTON_COLLAPSE => {
                    if let Some(view) = self.view.get()
                        && let Some(v) = tree.get_mut::<TreeView>(view)
                    {
                        if c == BUTTON_EXPAND {
                            v.expand_all();
                        } else {
                            v.collapse_all();
                        }
                        tree.invalidate(tree.frame(view));
                    }
                }
                _ => {}
            }
        }
        // How to get coverage while none is shown.
        if let Some(e) = self.empty.get() {
            let none = !self.showing();
            if tree.is_hidden(e) == none {
                tree.set_hidden(e, !none);
            }
        }
        let Some(view) = self.view.get() else { return };
        if !self.dirty {
            return;
        }
        self.dirty = false;
        *self.targets.borrow_mut() = self
            .entries
            .iter()
            .map(|e| {
                if e.is_file {
                    (e.path.clone(), e.first_uncovered)
                } else {
                    (PathBuf::new(), 0)
                }
            })
            .collect();
        let file_tree = self.file_tree(root);
        if let Some(v) = tree.get_mut::<TreeView>(view) {
            v.set_tree(file_tree);
            v.set_node_details(
                self.entries
                    .iter()
                    .map(|e| Some(e.counts.columns()))
                    .collect(),
            );
            // Files with their languages' icons; folders as folders.
            v.set_node_icons(
                self.entries
                    .iter()
                    .map(|e| e.is_file.then(|| icon(&e.path)))
                    .collect(),
            );
            v.expand_all();
        }
        tree.invalidate(tree.frame(view));
    }

    /// The tree as the view shows it: the project, then its folders and
    /// files that have coverage (their counts are its detail columns).
    fn file_tree(&self, root: &Path) -> FileTree {
        let mut nodes = Vec::new();
        let mut index: HashMap<PathBuf, u32> = HashMap::new();
        for (i, e) in self.entries.iter().enumerate() {
            let parent = e
                .path
                .parent()
                .and_then(|p| index.get(p).copied())
                .unwrap_or(0);
            let name = if i == 0 {
                root.file_name().map_or_else(
                    || root.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            } else {
                e.path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            };
            let depth = if i == 0 {
                0
            } else {
                nodes.get(parent as usize).map_or(0, |n: &Node| n.depth + 1)
            };
            index.insert(e.path.clone(), i as u32);
            if i > 0 {
                let p: &mut Node = &mut nodes[parent as usize];
                p.children.push(i as u32);
            }
            nodes.push(Node {
                name: name.into(),
                parent,
                children: Vec::new(),
                is_dir: !e.is_file,
                depth,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            });
        }
        if nodes.is_empty() {
            return empty_tree();
        }
        FileTree {
            root: PathBuf::new(),
            nodes,
            mounts: Vec::new(),
        }
    }

    /// The tree's rows' texts (tests).
    #[cfg(test)]
    pub fn rows(&self, root: &Path) -> Vec<String> {
        self.file_tree(root)
            .nodes
            .iter()
            .zip(&self.entries)
            .map(|(n, e)| {
                format!(
                    "{}{}   {}",
                    "  ".repeat(n.depth as usize),
                    n.name,
                    e.counts.text()
                )
            })
            .collect()
    }
}

/// The project, its folders and files with coverage, parents before
/// children (by path), each with its counts added up.
fn entries<'a>(root: &Path, files: impl Iterator<Item = &'a FileCoverage>) -> Vec<Entry> {
    let mut by_path: BTreeMap<PathBuf, Entry> = BTreeMap::new();
    by_path.insert(
        root.to_path_buf(),
        Entry {
            path: root.to_path_buf(),
            ..Default::default()
        },
    );
    for f in files {
        // Files outside the project (a library's) under it as they are.
        let counts = f.counts();
        let first_uncovered = f
            .lines
            .iter()
            .find(|(_, c)| c.hits == 0)
            .or_else(|| f.lines.iter().next())
            .map_or(0, |(l, _)| *l);
        by_path.insert(
            f.path.clone(),
            Entry {
                path: f.path.clone(),
                is_file: true,
                counts,
                first_uncovered,
            },
        );
        let mut up = f.path.parent();
        while let Some(dir) = up {
            if !dir.starts_with(root) {
                break;
            }
            by_path
                .entry(dir.to_path_buf())
                .or_insert_with(|| Entry {
                    path: dir.to_path_buf(),
                    ..Default::default()
                })
                .counts
                .add(counts);
            if dir == root {
                break;
            }
            up = dir.parent();
        }
        if !f.path.starts_with(root) {
            by_path.get_mut(root).expect("the root").counts.add(counts);
        }
    }
    // Outside the project: straight under it.
    let mut out: Vec<Entry> = Vec::new();
    for (_, e) in by_path {
        out.push(e);
    }
    let root_first = out.iter().position(|e| e.path == root).unwrap_or(0);
    let r = out.remove(root_first);
    out.insert(0, r);
    out
}

fn empty_tree() -> FileTree {
    FileTree {
        root: PathBuf::new(),
        nodes: vec![Node {
            name: "".into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }],
        mounts: Vec::new(),
    }
}

/// The window's empty state, as the Run window's (D-452): how to get
/// coverage, with links to Run with Coverage, Show Coverage Data and the
/// help page.
fn empty_state(tree: &mut WidgetTree, clicks: &Rc<RefCell<Vec<usize>>>) -> WidgetId {
    use oxide_ui::kit::taffy::{AlignItems, LengthPercentage};
    use oxide_ui::kit::widgets::{Label, Link};
    let muted = oxide_ui::theme::UI_TEXT_SECONDARY;
    let column = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(7.0),
        },
        ..Default::default()
    }));
    let row = |tree: &mut WidgetTree| {
        tree.add_child(
            column,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                ..Default::default()
            }),
        )
    };
    let link = |tree: &mut WidgetTree, parent: WidgetId, text: &str, click: usize| {
        let c = clicks.clone();
        tree.add_child(
            parent,
            Link::new(text).on_click(move |_| c.borrow_mut().push(click)),
        )
    };
    tree.add_child(
        column,
        Label::new("No coverage data. To see some, do one of the following:").color(muted),
    );
    let run = row(tree);
    tree.add_child(run, Label::new("— ").color(muted));
    link(tree, run, "Run with Coverage", LINK_RUN);
    tree.add_child(
        run,
        Label::new(" the selected configuration, or choose it from a ▶ in the gutter").color(muted),
    );
    let data = row(tree);
    tree.add_child(
        data,
        Label::new("— Show a suite kept earlier: ").color(muted),
    );
    link(tree, data, "Show Coverage Data…", BUTTON_DATA);
    tree.add_child(data, Label::new(" (⌥⌘F6)").color(muted));
    let help = row(tree);
    if let Some(p) = tree.get_mut_quiet::<Panel>(help) {
        p.style.margin.top = LengthPercentageAuto::length(16.0);
    }
    let c = clicks.clone();
    tree.add_child(
        help,
        Link::new("Code coverage")
            .icon(oxide_ui::icons::help())
            .on_click(move |_| c.borrow_mut().push(LINK_HELP)),
    );
    column
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "SF:/p/src/main.rs\nFN:1,main\nFNDA:1,main\nFNF:2\nFNH:1\nDA:1,1\nDA:2,3\nDA:4,0\nBRDA:2,0,0,1\nBRDA:2,0,1,0\nend_of_record\nSF:src/lib.rs\nDA:1,0\nFNF:1\nFNH:0\nend_of_record\n";

    #[test]
    fn lcov_reports_are_read() {
        let files = parse_lcov(REPORT, Path::new("/p"));
        assert_eq!(files.len(), 2);
        let main = &files[0];
        assert_eq!(main.path, Path::new("/p/src/main.rs"));
        assert_eq!(
            main.lines[&1],
            Line {
                hits: 3,
                branches: 2,
                taken: 1
            }
        );
        assert_eq!(main.functions, (1, 2));
        assert_eq!(
            main.marks().collect::<Vec<_>>(),
            [
                (0, Mark::Full, 1),
                (1, Mark::Partial, 3),
                (3, Mark::None, 0)
            ]
        );
        assert_eq!(main.counts().text(), "66% lines (2/3), 50% functions (1/2)");
        assert_eq!(
            files[1].path,
            Path::new("/p/src/lib.rs"),
            "relative to the root"
        );
    }

    #[test]
    fn suites_merge_and_the_tree_adds_up() {
        let root = Path::new("/p");
        let mut c = Coverage::default();
        let a = parse_lcov(REPORT, root);
        let b = parse_lcov("SF:/p/src/main.rs\nDA:4,2\nend_of_record\n", root);
        for (i, files) in [a, b].into_iter().enumerate() {
            c.suites.push(Suite {
                name: format!("s{i}"),
                time: 0,
                report: PathBuf::new(),
                files: Some(files),
            });
        }
        c.show(root, &[0], None);
        assert_eq!(c.marks(Path::new("/p/src/main.rs"))[&3], (Mark::None, 0));
        assert_eq!(
            c.rows(root),
            [
                "p   50% lines (2/4), 33% functions (1/3)",
                "  src   50% lines (2/4), 33% functions (1/3)",
                "    lib.rs   0% lines (0/1), 0% functions (0/1)",
                "    main.rs   66% lines (2/3), 50% functions (1/2)",
            ]
        );
        // Merged with the second: line 4 run there.
        let g = c.generation;
        c.show(root, &[0, 1], None);
        assert!(c.generation > g);
        assert_eq!(c.marks(Path::new("/p/src/main.rs"))[&3], (Mark::Full, 2));
        c.hide(root);
        assert!(c.marks(Path::new("/p/src/main.rs")).is_empty());
        assert!(!c.showing());
    }
}
