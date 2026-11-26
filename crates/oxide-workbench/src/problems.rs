//! The Problems tool window (⌘6, D-104, D-309), as IntelliJ's: a switch
//! between **File** (the active file's problems) and **Project** (every
//! file a check reported on, and open files' own), and a filter field over
//! a tree of files, each with its errors and warnings under it (an icon by
//! severity, the message, where). Errors come first, then by line; files
//! by path. Typing in the filter keeps the problems whose message or file
//! contains it, matches highlighted. Enter or a double-click goes there.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_lsp::{Diagnostic, Severity};
use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, PopUpButton, SearchField, SegmentedControl, Toggle};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::{Anchor, ToolWindow};

/// Files' icons, by name.
type IconFor = Rc<dyn Fn(&str) -> Icon>;

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

/// Which problems show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The active file's.
    #[default]
    File,
    /// Every file's.
    Project,
}

/// A problem as listed.
#[derive(Clone, Debug, PartialEq)]
struct Problem {
    error: bool,
    message: String,
    line: u32,
    col: u32,
}

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync.
#[derive(Default)]
struct View {
    tree: Cell<Option<WidgetId>>,
    note: Cell<Option<WidgetId>>,
    scope: Cell<Scope>,
    query: RefCell<String>,
    options: Cell<Options>,
    dirty: Cell<bool>,
    /// Each node's place to go: a file's start, a problem's position.
    targets: RefCell<Vec<Option<(PathBuf, u32, u32)>>>,
    /// Files' icons, by name (the workbench's, as the Project tree's).
    icon_for: RefCell<Option<IconFor>>,
}

pub struct Problems {
    view: Rc<View>,
    /// What's shown: (scope, file, diagnostics generation, query).
    shown: Option<(Scope, Option<PathBuf>, u64, String)>,
}

impl Default for Problems {
    fn default() -> Self {
        let view = Rc::new(View::default());
        view.dirty.set(true);
        Self { view, shown: None }
    }
}

fn node(name: &str, parent: u32, depth: u16, is_dir: bool) -> Node {
    Node {
        name: name.into(),
        parent,
        children: Vec::new(),
        is_dir,
        depth,
        kind: None,
        unloaded: false,
    }
}

impl Problems {
    /// The Problems tool window (bottom, ⌘6); files' icons from `icon_for`
    /// (by name).
    pub fn tool_window(&self, icon_for: Rc<dyn Fn(&str) -> Icon>) -> ToolWindow {
        let view = self.view.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "problems".into(),
            title: "Problems".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_problems().clone()),
            stripe_label: "!".into(),
            keys: Some("cmd+6".into()),
            open: false,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                *view.icon_for.borrow_mut() = Some(icon_for.clone());
                content(tree, view.clone(), wb.clone())
            }),
        }
    }

    /// Show the problems if they, the file, the scope or the filter
    /// changed since last time. `generation` changes whenever any
    /// diagnostics arrive; `project` lists every file's (asked for only
    /// in the Project scope).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        file: Option<&Path>,
        diagnostics: &[Diagnostic],
        generation: u64,
        root: &Path,
        project: impl FnOnce() -> Vec<(PathBuf, Vec<Diagnostic>)>,
    ) {
        let scope = self.view.scope.get();
        let query = self.view.query.borrow().clone();
        let key = (
            scope,
            file.map(Path::to_path_buf),
            generation,
            query.clone(),
        );
        let dirty = self.view.dirty.replace(false);
        if !dirty && self.shown.as_ref() == Some(&key) {
            return;
        }
        self.shown = Some(key);
        let files: Vec<(PathBuf, Vec<Problem>)> = match scope {
            Scope::File => file
                .map(|f| vec![(f.to_path_buf(), problems(diagnostics))])
                .unwrap_or_default(),
            Scope::Project => {
                let mut all: Vec<(PathBuf, Vec<Problem>)> = project()
                    .into_iter()
                    .map(|(p, d)| (p, problems(&d)))
                    .filter(|(_, p)| !p.is_empty())
                    .collect();
                all.sort_by(|a, b| a.0.cmp(&b.0));
                all
            }
        };
        let icon_for = self.view.icon_for.borrow().clone();
        let icon = |name: &str| match &icon_for {
            Some(f) => f(name),
            None => oxide_ui::icons::for_file(name).clone(),
        };
        let r = rows(&files, &query, root, &icon, self.view.options.get());
        let shown = r.nodes.len() > 1;
        let note = match (scope, file, shown, query.is_empty()) {
            (_, _, true, _) => None,
            (_, _, false, false) => Some("Nothing matches".to_string()),
            (Scope::File, None, ..) => Some("No file open".to_string()),
            (Scope::File, Some(f), ..) => Some(format!(
                "No problems in {}",
                f.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            )),
            (Scope::Project, ..) => Some("No problems found".to_string()),
        };
        let (Some(list), Some(label)) = (self.view.tree.get(), self.view.note.get()) else {
            return;
        };
        if let Some(l) = tree.get_mut::<Label>(label) {
            l.set_text(note.clone().unwrap_or_default());
        }
        tree.set_hidden(label, note.is_none());
        tree.set_hidden(list, !shown);
        *self.view.targets.borrow_mut() = r.targets;
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.set_tree(FileTree {
                root: PathBuf::new(),
                nodes: r.nodes,
            });
            v.set_node_icons(r.icons);
            v.set_node_details(r.details);
            v.set_node_spans(r.spans);
            // Files open: their problems are what's to see.
            v.expand_all();
        }
        tree.set_needs_layout();
    }
}

/// The window's widgets: the scope and the filter over the note and the
/// tree.
fn content(tree: &mut WidgetTree, view: Rc<View>, wb: crate::WorkbenchHandle) -> WidgetId {
    let host = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }));
    let pad = |v: f32| LengthPercentage::length(v);
    let row = tree.add_child(
        host,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(8.0),
                height: pad(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(2.0),
                bottom: pad(6.0),
            },
            ..Default::default()
        }),
    );
    let scope = tree.add_child(
        row,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(150.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }),
    );
    let v = view.clone();
    tree.add_child(
        scope,
        SegmentedControl::new(vec!["File".into(), "Project".into()], 0).on_change(move |_, i| {
            v.scope
                .set(if i == 0 { Scope::File } else { Scope::Project });
            v.dirty.set(true);
        }),
    );
    let field = tree.add_child(
        row,
        Panel::new(Style {
            flex_grow: 1.0,
            ..Default::default()
        }),
    );
    let v = view.clone();
    tree.add_child(
        field,
        SearchField::new("Filter problems")
            .leading(oxide_ui::icons::general_search().clone(), |_, _| {})
            .on_change(move |_, text| {
                *v.query.borrow_mut() = text.trim().to_string();
                v.dirty.set(true);
            }),
    );
    // Which severities, and grouping by them (D-310).
    let v = view.clone();
    tree.add_child(
        row,
        PopUpButton::new(
            vec![
                "Errors and warnings".into(),
                "Errors only".into(),
                "Warnings only".into(),
            ],
            0,
        )
        .flat()
        .chevron()
        .on_change(move |_, i| {
            let mut o = v.options.get();
            o.show = match i {
                1 => Show::Errors,
                2 => Show::Warnings,
                _ => Show::All,
            };
            v.options.set(o);
            v.dirty.set(true);
        }),
    );
    let v = view.clone();
    tree.add_child(
        row,
        Toggle::new("Group by severity", false).on_change(move |_, on| {
            let mut o = v.options.get();
            o.group = on;
            v.options.set(o);
            v.dirty.set(true);
        }),
    );
    let note = tree.add_child(
        host,
        Label::new("").color(theme::TEXT_MUTED).with_style(Style {
            flex_shrink: 0.0,
            margin: oxide_ui::kit::taffy::Rect {
                left: oxide_ui::kit::taffy::LengthPercentageAuto::length(12.0),
                right: oxide_ui::kit::taffy::LengthPercentageAuto::length(8.0),
                top: oxide_ui::kit::taffy::LengthPercentageAuto::length(2.0),
                bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(4.0),
            },
            ..Default::default()
        }),
    );
    let v = view.clone();
    let mut list = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
    })
    .on_open_node(move |_, n| {
        if let Some(Some((path, line, col))) = v.targets.borrow().get(n as usize) {
            wb.open_at(path.clone(), (*line, *col));
        }
    });
    list.set_hide_root(true);
    list.set_indent_guides(true);
    let list = tree.add_child(host, list);
    tree.set_hidden(list, true);
    view.tree.set(Some(list));
    view.note.set(Some(note));
    view.dirty.set(true);
    host
}

/// Errors and warnings (hints and notes left out), errors first, then by
/// line.
fn problems(diagnostics: &[Diagnostic]) -> Vec<Problem> {
    let mut shown: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error | Severity::Warning))
        .collect();
    shown.sort_by_key(|d| {
        (
            d.severity != Severity::Error,
            d.range.start.line,
            d.range.start.character,
        )
    });
    shown
        .into_iter()
        .map(|d| Problem {
            error: d.severity == Severity::Error,
            // The first line: rust-analyzer adds notes below it.
            message: d.message.lines().next().unwrap_or("").to_string(),
            line: d.range.start.line,
            col: d.range.start.character,
        })
        .collect()
}

/// Where `query` is in `text` (bytes), ignoring case.
fn found(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    if query.is_empty() {
        return None;
    }
    let (t, q) = (text.to_lowercase(), query.to_lowercase());
    let at = t.find(&q)?;
    // Lowercasing ASCII keeps byte offsets; other text: no highlight.
    Some(if t.len() == text.len() {
        at..at + q.len()
    } else {
        0..0
    })
}

/// The tree's nodes and what goes with them.
struct Rows {
    nodes: Vec<Node>,
    icons: Vec<Option<Icon>>,
    details: Vec<Option<Vec<String>>>,
    spans: Vec<Option<NodeSpans>>,
    targets: Vec<Option<(PathBuf, u32, u32)>>,
}

/// "2 errors, 1 warning".
fn counts(problems: &[&Problem]) -> String {
    let errors = problems.iter().filter(|p| p.error).count();
    let warnings = problems.len() - errors;
    let n = |k: usize, what: &str| format!("{k} {what}{}", if k == 1 { "" } else { "s" });
    match (errors, warnings) {
        (e, 0) => n(e, "error"),
        (0, w) => n(w, "warning"),
        (e, w) => format!("{}, {}", n(e, "error"), n(w, "warning")),
    }
}

/// Which severities show (D-310).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    All,
    Errors,
    Warnings,
}

/// How the tree is laid out: the severities shown, and whether files sit
/// under an Errors and a Warnings node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub show: Show,
    pub group: bool,
}

/// The tree for `files` filtered by `query`: a file matching keeps all its
/// problems, else only the problems matching. Files' icons from `icon`.
fn rows(
    files: &[(PathBuf, Vec<Problem>)],
    query: &str,
    root: &Path,
    icon: &dyn Fn(&str) -> Icon,
    opts: Options,
) -> Rows {
    let mut r = Rows {
        nodes: vec![node("", 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        targets: vec![None],
    };
    let shows = |error: bool| match opts.show {
        Show::All => true,
        Show::Errors => error,
        Show::Warnings => !error,
    };
    if !opts.group {
        add_files(&mut r, 0, 1, files, query, root, icon, &|p| shows(p.error));
        return r;
    }
    for (error, title) in [(true, "Errors"), (false, "Warnings")] {
        if !shows(error) {
            continue;
        }
        let gid = r.nodes.len() as u32;
        r.nodes[0].children.push(gid);
        r.nodes.push(node(title, 0, 1, true));
        r.icons.push(Some(severity_icon(error)));
        r.details.push(None);
        r.spans.push(None);
        r.targets.push(None);
        let n = add_files(&mut r, gid, 2, files, query, root, icon, &|p| {
            p.error == error
        });
        if n == 0 {
            // No such problems: no node.
            r.nodes.truncate(gid as usize);
            r.icons.truncate(gid as usize);
            r.details.truncate(gid as usize);
            r.spans.truncate(gid as usize);
            r.targets.truncate(gid as usize);
            r.nodes[0].children.pop();
        } else {
            r.details[gid as usize] = Some(vec![n.to_string()]);
        }
    }
    r
}

fn severity_icon(error: bool) -> Icon {
    if error {
        oxide_ui::icons::problem_error().clone()
    } else {
        oxide_ui::icons::problem_warning().clone()
    }
}

/// Each of `files` with the problems `keep` and the query keep, under node
/// `parent` at `depth`; how many problems that was.
#[allow(clippy::too_many_arguments)]
fn add_files(
    r: &mut Rows,
    parent: u32,
    depth: u16,
    files: &[(PathBuf, Vec<Problem>)],
    query: &str,
    root: &Path,
    icon: &dyn Fn(&str) -> Icon,
    keep: &dyn Fn(&Problem) -> bool,
) -> usize {
    let hit = |text: &str| {
        found(text, query).map(|range| {
            let style = SpanStyle {
                color: MATCH.get(),
                bold: true,
                ..Default::default()
            };
            vec![(range, style)]
        })
    };
    let mut total = 0;
    for (path, problems) in files {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string();
        let file_hit = hit(&rel);
        let kept: Vec<&Problem> = problems
            .iter()
            .filter(|p| keep(p))
            .filter(|p| {
                query.is_empty() || file_hit.is_some() || found(&p.message, query).is_some()
            })
            .collect();
        if kept.is_empty() {
            continue;
        }
        total += kept.len();
        let id = r.nodes.len() as u32;
        r.nodes[parent as usize].children.push(id);
        r.nodes.push(node(&rel, parent, depth, true));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        r.icons.push(Some(icon(&name)));
        r.details.push(Some(vec![counts(&kept)]));
        r.spans.push(file_hit);
        r.targets.push(Some((path.clone(), 0, 0)));
        for p in kept {
            let pid = r.nodes.len() as u32;
            r.nodes[id as usize].children.push(pid);
            r.nodes.push(node(&p.message, id, depth + 1, false));
            r.icons.push(Some(severity_icon(p.error)));
            r.details
                .push(Some(vec![format!(":{}:{}", p.line + 1, p.col + 1)]));
            r.spans.push(hit(&p.message));
            r.targets.push(Some((path.clone(), p.line, p.col)));
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_lsp::{Position, Range};

    fn diag(line: u32, severity: Severity, message: &str) -> Diagnostic {
        let p = Position { line, character: 4 };
        Diagnostic {
            range: Range { start: p, end: p },
            severity,
            message: message.into(),
            code: None,
            source: None,
        }
    }

    fn no_icon(name: &str) -> Icon {
        oxide_ui::icons::for_file(name).clone()
    }

    fn names(r: &Rows) -> Vec<String> {
        r.nodes[1..]
            .iter()
            .zip(&r.details[1..])
            .map(|(n, d)| format!("{} {}", n.name, d.as_ref().map_or("", |d| &d[0])))
            .collect()
    }

    #[test]
    fn errors_first_then_by_line_hints_left_out() {
        let ds = vec![
            diag(9, Severity::Warning, "unused variable"),
            diag(20, Severity::Error, "mismatched types\nexpected u32"),
            diag(3, Severity::Error, "cannot find value"),
            diag(1, Severity::Hint, "consider"),
        ];
        let files = vec![(PathBuf::from("/r/src/a.rs"), problems(&ds))];
        let r = rows(&files, "", Path::new("/r"), &no_icon, Options::default());
        assert_eq!(
            names(&r),
            [
                "src/a.rs 2 errors, 1 warning",
                "cannot find value :4:5",
                "mismatched types :21:5",
                "unused variable :10:5",
            ]
        );
        // Each problem goes to its place; the file to its start.
        assert_eq!(r.targets[2], Some((PathBuf::from("/r/src/a.rs"), 3, 4)));
        assert_eq!(r.targets[1], Some((PathBuf::from("/r/src/a.rs"), 0, 0)));
        assert_eq!(r.nodes[2].depth, 2);
    }

    #[test]
    fn the_filter_keeps_matching_problems_or_whole_files() {
        let files = vec![
            (
                PathBuf::from("/r/src/a.rs"),
                problems(&[
                    diag(1, Severity::Error, "mismatched types"),
                    diag(2, Severity::Warning, "unused import"),
                ]),
            ),
            (
                PathBuf::from("/r/src/b.rs"),
                problems(&[diag(5, Severity::Warning, "unused variable")]),
            ),
        ];
        let r = rows(
            &files,
            "UNUSED",
            Path::new("/r"),
            &no_icon,
            Options::default(),
        );
        assert_eq!(
            names(&r),
            [
                "src/a.rs 1 warning",
                "unused import :3:5",
                "src/b.rs 1 warning",
                "unused variable :6:5",
            ]
        );
        assert_eq!(r.spans[2].as_ref().unwrap()[0].0, 0..6, "the match lit");
        // A file's name matching keeps all its problems.
        let r = rows(
            &files,
            "b.rs",
            Path::new("/r"),
            &no_icon,
            Options::default(),
        );
        assert_eq!(names(&r), ["src/b.rs 1 warning", "unused variable :6:5"]);
        assert_eq!(
            rows(&files, "zzz", Path::new("/r"), &no_icon, Options::default())
                .nodes
                .len(),
            1
        );
    }

    /// Errors only, warnings only, and grouped by severity: an Errors and a
    /// Warnings node over the files, each with its count, none when empty
    /// (D-310).
    #[test]
    fn severities_filter_and_group() {
        let files = vec![
            (
                PathBuf::from("/r/a.rs"),
                problems(&[
                    diag(1, Severity::Error, "bad type"),
                    diag(2, Severity::Warning, "unused"),
                ]),
            ),
            (
                PathBuf::from("/r/b.rs"),
                problems(&[diag(3, Severity::Warning, "dead code")]),
            ),
        ];
        let opts = |show, group| Options { show, group };
        let r = rows(
            &files,
            "",
            Path::new("/r"),
            &no_icon,
            opts(Show::Errors, false),
        );
        assert_eq!(names(&r), ["a.rs 1 error", "bad type :2:5"]);
        let r = rows(
            &files,
            "",
            Path::new("/r"),
            &no_icon,
            opts(Show::Warnings, false),
        );
        assert_eq!(
            names(&r),
            [
                "a.rs 1 warning",
                "unused :3:5",
                "b.rs 1 warning",
                "dead code :4:5"
            ]
        );
        let r = rows(&files, "", Path::new("/r"), &no_icon, opts(Show::All, true));
        assert_eq!(
            names(&r),
            [
                "Errors 1",
                "a.rs 1 error",
                "bad type :2:5",
                "Warnings 2",
                "a.rs 1 warning",
                "unused :3:5",
                "b.rs 1 warning",
                "dead code :4:5",
            ]
        );
        assert_eq!((r.nodes[2].depth, r.nodes[3].depth), (2, 3));
        // Nothing to group: no node.
        let r = rows(
            &files,
            "dead",
            Path::new("/r"),
            &no_icon,
            opts(Show::All, true),
        );
        assert_eq!(
            names(&r),
            ["Warnings 1", "b.rs 1 warning", "dead code :4:5"]
        );
    }

    /// The scope switches what's listed: the active file, or every file
    /// reported (the project's list asked for only then); the note says
    /// why nothing shows.
    #[test]
    fn the_scope_chooses_the_file_or_the_project() {
        let mut tree = WidgetTree::new();
        let mut p = Problems::default();
        let host = content(&mut tree, p.view.clone(), crate::WorkbenchHandle::default());
        let _ = host;
        let a = [diag(1, Severity::Error, "in a")];
        let project = || {
            vec![
                (PathBuf::from("/r/a.rs"), a.to_vec()),
                (
                    PathBuf::from("/r/b.rs"),
                    vec![diag(2, Severity::Warning, "in b")],
                ),
            ]
        };
        let mut asked = false;
        p.sync(
            &mut tree,
            Some(Path::new("/r/a.rs")),
            &a,
            1,
            Path::new("/r"),
            || {
                asked = true;
                project()
            },
        );
        assert!(!asked, "the file scope doesn't need the project");
        let list = p.view.tree.get().unwrap();
        let count = |tree: &mut WidgetTree| tree.get_mut::<TreeView>(list).unwrap().row_count();
        assert_eq!(count(&mut tree), 2, "a.rs and its problem");
        p.view.scope.set(Scope::Project);
        p.sync(
            &mut tree,
            Some(Path::new("/r/a.rs")),
            &a,
            1,
            Path::new("/r"),
            project,
        );
        assert_eq!(count(&mut tree), 4, "both files, open");
        // No file and the file scope: says so.
        p.view.scope.set(Scope::File);
        p.sync(&mut tree, None, &[], 2, Path::new("/r"), project);
        assert!(tree.is_hidden(list));
        let note = p.view.note.get().unwrap();
        assert!(!tree.is_hidden(note));
        assert_eq!(tree.get_mut::<Label>(note).unwrap().text(), "No file open");
    }
}
