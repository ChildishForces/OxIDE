//! File structure (D-218): the active file's symbols as a tree, from its
//! syntax tree (the symbols breadcrumbs use), in the Structure tool window
//! (left, ⌘7) and the File Structure popup (⌘F12), IntelliJ's. Enter or a
//! double-click goes to a symbol; the tool window follows the caret.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_ui::kit::widgets::{Label, Panel, Popup};
use oxide_ui::kit::{OverlayOptions, Placement, WidgetId, WidgetTree, taffy};
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::syntax::Syntax;
use crate::{Anchor, ToolWindow};

/// The Structure window's toolbar (S23, IntelliJ's): sort by name, by
/// visibility; show fields, non-public members. Each a switch, kept as a
/// setting.
pub const SORT_ALPHABETICALLY: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("structure.sortAlphabetically");
pub const SORT_BY_VISIBILITY: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("structure.sortByVisibility");
pub const SHOW_FIELDS: oxide_ui::kit::Action = oxide_ui::kit::Action::new("structure.showFields");
pub const SHOW_NON_PUBLIC: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("structure.showNonPublic");

/// The switches: action, setting key, title.
pub const SWITCHES: [(oxide_ui::kit::Action, &str, &str); 4] = [
    (
        SORT_ALPHABETICALLY,
        "structure.sort_alphabetically",
        "Sort Alphabetically",
    ),
    (
        SORT_BY_VISIBILITY,
        "structure.sort_by_visibility",
        "Sort by Visibility",
    ),
    (SHOW_FIELDS, "structure.show_fields", "Show Fields"),
    (
        SHOW_NON_PUBLIC,
        "structure.show_non_public",
        "Show Non-Public",
    ),
];

/// The arrangement the switches' settings make.
pub fn arrangement_of(s: &crate::settings::Settings) -> Arrangement {
    Arrangement {
        alphabetical: s.bool(SWITCHES[0].1),
        by_visibility: s.bool(SWITCHES[1].1),
        fields: s.bool(SWITCHES[2].1),
        non_public: s.bool(SWITCHES[3].1),
    }
}

/// How deep and how many symbols an outline goes.
const MAX_DEPTH: u16 = 8;
const MAX_SYMBOLS: usize = 5_000;
/// The tool window rebuilds at most this often while the text changes.
const REBUILD_EVERY: Duration = Duration::from_millis(250);

/// A file's symbols: node 0 is the file; each other one is a symbol with
/// where it is (line, UTF-16 column).
pub struct Outline {
    pub tree: FileTree,
    pub icons: Vec<Option<oxide_render::Icon>>,
    /// Each symbol's visibility mark (D-233).
    pub marks: Vec<Option<oxide_render::Icon>>,
    pub at: Vec<(u32, u32)>,
    /// Each symbol's start byte (to find the one around the caret).
    pub starts: Vec<usize>,
    /// Each symbol's lines, first to last (S19: its VCS colour).
    pub lines: Vec<(usize, usize)>,
    /// Each symbol's syntax kind and visibility (S23: sorting and
    /// filtering).
    pub kinds: Vec<&'static str>,
    pub vis: Vec<Option<oxide_syntax::Visibility>>,
}

/// How the structure is shown (S23, IntelliJ's Structure toolbar): sorted
/// by name, by visibility (public first), with fields, with what isn't
/// public.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrangement {
    pub alphabetical: bool,
    pub by_visibility: bool,
    pub fields: bool,
    pub non_public: bool,
}

impl Default for Arrangement {
    fn default() -> Self {
        Self {
            alphabetical: false,
            by_visibility: false,
            fields: true,
            non_public: true,
        }
    }
}

/// A field, as Show Fields means it: a struct's or class's member that
/// holds a value (`field_declaration`, `property_signature`…).
fn is_field(kind: &str) -> bool {
    kind.contains("field") || kind.contains("property")
}

/// Sort and filter every symbol's children as `a` says (the file's own
/// order otherwise); nodes keep their ids.
pub fn arrange(o: &mut Outline, a: Arrangement) {
    let rank = |v: Option<oxide_syntax::Visibility>| match v {
        Some(oxide_syntax::Visibility::Public) => 0,
        None => 1,
        Some(oxide_syntax::Visibility::Restricted) => 2,
        Some(oxide_syntax::Visibility::Private) => 3,
    };
    for i in 0..o.tree.nodes.len() {
        let mut kids = std::mem::take(&mut o.tree.nodes[i].children);
        kids.retain(|&k| {
            let k = k as usize;
            (a.fields || !is_field(o.kinds[k]))
                && (a.non_public
                    || !matches!(
                        o.vis[k],
                        Some(
                            oxide_syntax::Visibility::Private
                                | oxide_syntax::Visibility::Restricted
                        )
                    ))
        });
        if a.by_visibility {
            kids.sort_by_key(|&k| rank(o.vis[k as usize]));
        }
        if a.alphabetical {
            // Stable: within a visibility when both are on.
            kids.sort_by(|&x, &y| {
                let (vx, vy) = (rank(o.vis[x as usize]), rank(o.vis[y as usize]));
                let by_vis = if a.by_visibility {
                    vx.cmp(&vy)
                } else {
                    std::cmp::Ordering::Equal
                };
                by_vis.then_with(|| {
                    o.tree.nodes[x as usize]
                        .name
                        .to_lowercase()
                        .cmp(&o.tree.nodes[y as usize].name.to_lowercase())
                })
            });
        }
        o.tree.nodes[i].children = kids;
    }
}

/// The structure narrowed to symbols whose names match `query` (fuzzy, as
/// speed search matches) and the symbols around them (S23: the File
/// Structure popup as you type).
pub fn narrowed(full: &FileTree, query: &str) -> FileTree {
    let mut t = full.clone();
    if query.is_empty() {
        return t;
    }
    // Bottom up: a node stays if it matches or keeps a child.
    let n = t.nodes.len();
    let mut keep = vec![false; n];
    for i in (1..n).rev() {
        let own = oxide_ui::fuzzy::fuzzy_match(&t.nodes[i].name, query).is_some();
        keep[i] = own || t.nodes[i].children.iter().any(|&c| keep[c as usize]);
    }
    for i in 0..n {
        let kids: Vec<u32> = t.nodes[i]
            .children
            .iter()
            .copied()
            .filter(|&c| keep[c as usize])
            .collect();
        t.nodes[i].children = kids;
        t.nodes[i].is_dir = i == 0 || !t.nodes[i].children.is_empty();
    }
    t
}

/// The rows' VCS colours (S19, IntelliJ's): a symbol whose lines are all
/// added is the added colour, one with changes in it the modified colour;
/// by each row's path in the tree.
pub fn vcs_colors(
    o_tree: &FileTree,
    lines: &[(usize, usize)],
    changes: &[oxide_editor::ChangeMarker],
) -> std::collections::HashMap<String, oxide_ui::theme::Paint> {
    use oxide_editor::ChangeKind;
    let mut out = std::collections::HashMap::new();
    for (i, &(a, b)) in lines.iter().enumerate().skip(1) {
        let touched: Vec<&oxide_editor::ChangeMarker> = changes
            .iter()
            .filter(|c| {
                if c.kind == ChangeKind::Deleted {
                    c.lines.start > a && c.lines.start <= b
                } else {
                    c.lines.start <= b && c.lines.end > a
                }
            })
            .collect();
        if touched.is_empty() {
            continue;
        }
        let added = touched
            .iter()
            .any(|c| c.kind == ChangeKind::Added && c.lines.start <= a && c.lines.end > b);
        let paint = if added {
            oxide_ui::theme::VCS_ADDED
        } else {
            oxide_ui::theme::VCS_MODIFIED
        };
        out.insert(o_tree.path(i as u32), paint.into());
    }
    out
}

/// The outline of `editor`'s document (`primary` holds its parse), its
/// symbols' icons from `icon`.
pub fn outline(
    syntax: &Syntax,
    primary: WidgetId,
    e: &EditorView,
    path: &Path,
    icon: &dyn Fn(&str, Option<&str>) -> Option<oxide_render::Icon>,
    file_icon: &oxide_render::Icon,
) -> Outline {
    let rope = e.buffer.rope().clone();
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut nodes = vec![Node {
        name: name.clone().into(),
        parent: 0,
        children: Vec::new(),
        is_dir: true,
        depth: 0,
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }];
    let mut icons = vec![Some(file_icon.clone())];
    let mut marks = vec![None];
    let mut at = vec![(0, 0)];
    let mut starts = vec![0];
    let mut lines = vec![(0, usize::MAX)];
    let mut kinds = vec![""];
    let mut vis = vec![None];
    // Breadth first: (node, its start byte to ask for children; None for
    // the file).
    let mut queue = std::collections::VecDeque::from([(0u32, None::<usize>)]);
    while let Some((parent, start)) = queue.pop_front() {
        let depth = nodes[parent as usize].depth + 1;
        if depth > MAX_DEPTH {
            continue;
        }
        for sym in syntax.symbol_children(primary, &rope, start) {
            if nodes.len() >= MAX_SYMBOLS {
                break;
            }
            let id = nodes.len() as u32;
            nodes[parent as usize].children.push(id);
            let ch = rope.byte_to_char(sym.start.min(rope.len_bytes()));
            at.push(e.buffer.utf16_position(ch));
            starts.push(sym.start);
            lines.push((sym.line, sym.end_line));
            icons.push(icon(sym.kind, sym.parent_kind));
            marks.push(sym.visibility.map(visibility_mark));
            kinds.push(sym.kind);
            vis.push(sym.visibility);
            nodes.push(Node {
                name: sym.label.into(),
                parent,
                children: Vec::new(),
                is_dir: false,
                depth,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            });
            queue.push_back((id, Some(sym.start)));
        }
    }
    for (i, n) in nodes.iter_mut().enumerate() {
        n.is_dir = i == 0 || !n.children.is_empty();
    }
    Outline {
        tree: FileTree {
            root: path.to_path_buf(),
            nodes,
            mounts: Vec::new(),
        },
        icons,
        marks,
        at,
        starts,
        lines,
        kinds,
        vis,
    }
}

/// A symbol's visibility as IntelliJ marks it beside its icon (D-233).
pub fn visibility_mark(v: oxide_syntax::Visibility) -> oxide_render::Icon {
    use oxide_syntax::Visibility::*;
    match v {
        Public => oxide_ui::icons::visibility_public(),
        Restricted => oxide_ui::icons::visibility_restricted(),
        Private => oxide_ui::icons::visibility_private(),
    }
    .clone()
}

/// The symbol node around byte `at` (the innermost), if any.
fn node_at(
    o: &Outline,
    syntax: &Syntax,
    primary: WidgetId,
    e: &EditorView,
    at: usize,
) -> Option<u32> {
    let rope = e.buffer.rope().clone();
    let start = syntax.symbols_at(primary, &rope, at).last()?.start;
    o.starts
        .iter()
        .skip(1)
        .position(|&s| s == start)
        .map(|i| i as u32 + 1)
}

/// A tree view for an outline: expanded, symbols opening through `open`.
fn tree_view(o: &Outline, open: impl FnMut(u32) + 'static) -> TreeView {
    let mut open = open;
    let mut view = TreeView::new(o.tree.clone()).on_open_node(move |_, n| open(n));
    view.set_node_icons(o.icons.clone());
    view.set_node_marks(o.marks.clone());
    view.set_root_detail(String::new());
    view.expand_all();
    view
}

/// Where each node goes: the file and (line, UTF-16 column).
type Targets = Rc<RefCell<(PathBuf, Vec<(u32, u32)>)>>;

#[derive(Default)]
pub struct Structure {
    /// The tool window's tree, once built.
    view: Rc<Cell<Option<WidgetId>>>,
    /// Its host, and the note shown instead of the tree when the active
    /// tab has no structure (a chat, a diff; D-315).
    host: Rc<Cell<Option<WidgetId>>>,
    empty: Rc<Cell<Option<WidgetId>>>,
    targets: Targets,
    /// What it shows: the file, its text version; and when it was built.
    shown: Option<(PathBuf, u64)>,
    built: Option<Instant>,
    /// Its symbols' starts (to follow the caret) and the one selected.
    starts: Vec<usize>,
    /// Its symbols' lines and tree, and the changes they were coloured by
    /// (S19).
    lines: Vec<(usize, usize)>,
    paths: Option<FileTree>,
    coloured: Option<Vec<oxide_editor::ChangeMarker>>,
    selected: Option<u32>,
    /// The File Structure popup: its overlay and tree, where its nodes go,
    /// and the node chosen in it.
    popup: Option<(WidgetId, WidgetId)>,
    popup_targets: Targets,
    chosen: Rc<Cell<Option<u32>>>,
    /// How it's sorted and filtered (S23), the tool window's and the
    /// popup's; whether the popup narrows to what's typed, and its whole
    /// tree and the text it was last narrowed to.
    pub arrangement: Arrangement,
    pub narrow: bool,
    popup_full: Option<FileTree>,
    popup_query: String,
}

impl Structure {
    /// The Structure tool window (left, ⌘7).
    pub fn tool_window(&self) -> ToolWindow {
        let (view, targets) = (self.view.clone(), self.targets.clone());
        let (host_id, empty_id) = (self.host.clone(), self.empty.clone());
        ToolWindow {
            controls: crate::Controls {
                custom: vec![
                    crate::ToolControl {
                        icon: oxide_ui::icons::sort_alphabetically().clone(),
                        title: SWITCHES[0].2.into(),
                        action: SORT_ALPHABETICALLY,
                    },
                    crate::ToolControl {
                        icon: oxide_ui::icons::visibility_public().clone(),
                        title: SWITCHES[1].2.into(),
                        action: SORT_BY_VISIBILITY,
                    },
                    crate::ToolControl {
                        icon: oxide_ui::icons::show_fields().clone(),
                        title: SWITCHES[2].2.into(),
                        action: SHOW_FIELDS,
                    },
                    crate::ToolControl {
                        icon: oxide_ui::icons::visibility_private().clone(),
                        title: SWITCHES[3].2.into(),
                        action: SHOW_NON_PUBLIC,
                    },
                ],
                ..Default::default()
            },
            id: "structure".into(),
            title: "Structure".into(),
            anchor: Anchor::LeftSplit,
            icon: Some(oxide_ui::icons::tool_window_structure().clone()),
            stripe_label: "S".into(),
            keys: Some("cmd+7".into()),
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                let handle = wb.clone();
                let t = targets.clone();
                let empty = FileTree {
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
                };
                let mut v = TreeView::new(empty).on_open_node(move |_, n| {
                    let (path, at) = &*t.borrow();
                    if let Some(&pos) = at.get(n as usize).filter(|_| n > 0) {
                        handle.open_at(path.clone(), pos);
                    }
                });
                v.set_root_detail(String::new());
                let host = tree.add(Panel::new(taffy::Style {
                    flex_direction: taffy::FlexDirection::Column,
                    flex_grow: 1.0,
                    size: taffy::Size {
                        width: taffy::Dimension::percent(1.0),
                        height: taffy::Dimension::percent(1.0),
                    },
                    min_size: taffy::Size {
                        width: taffy::LengthPercentageAuto::length(0.0),
                        height: taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let id = tree.add_child(host, v);
                // Nothing to show (D-315): centred, as IntelliJ's empty text.
                let note = tree.add_child(
                    host,
                    Panel::new(taffy::Style {
                        flex_grow: 1.0,
                        justify_content: taffy::JustifyContent::CENTER,
                        align_items: taffy::AlignItems::CENTER,
                        ..Default::default()
                    }),
                );
                tree.add_child(
                    note,
                    Label::new("Nothing to show").color(oxide_ui::theme::TEXT_MUTED),
                );
                tree.set_hidden(note, true);
                view.set(Some(id));
                host_id.set(Some(host));
                empty_id.set(Some(note));
                host
            }),
        }
    }

    /// Keep the tool window on the active file's structure (rebuilt when
    /// the text changes, at most every `REBUILD_EVERY`) and the symbol
    /// around the caret selected.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        syntax: &Syntax,
        active: Option<(WidgetId, WidgetId, PathBuf)>,
        icon: &dyn Fn(&str, Option<&str>) -> Option<oxide_render::Icon>,
        file_icon: &dyn Fn(&str) -> oxide_render::Icon,
    ) {
        let (Some(view), Some(host)) = (self.view.get(), self.host.get()) else {
            return;
        };
        // Not while it's hidden (no frame).
        if tree.frame(host).w <= 0.0 {
            return;
        }
        // A tab with no structure (a chat, a diff, none): say so rather
        // than keep the last file's (D-315).
        let file =
            active.filter(|(editor, ..)| tree.get_mut_quiet::<EditorView>(*editor).is_some());
        self.show_empty(tree, view, file.is_none());
        let Some((editor, primary, path)) = file else {
            self.shown = None;
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let key = (path.clone(), e.buffer.version());
        let due = self.built.is_none_or(|t| t.elapsed() >= REBUILD_EVERY)
            || self.shown.as_ref().is_none_or(|(p, _)| *p != path);
        if self.shown.as_ref() != Some(&key) && due {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let mut o = outline(syntax, primary, e, &path, icon, &file_icon(&name));
            arrange(&mut o, self.arrangement);
            let caret = {
                let rope = e.buffer.rope();
                rope.char_to_byte(e.buffer.caret().min(rope.len_chars()))
            };
            let here = node_at(&o, syntax, primary, e, caret);
            *self.targets.borrow_mut() = (path.clone(), o.at.clone());
            self.starts = o.starts.clone();
            self.lines = o.lines.clone();
            self.paths = Some(o.tree.clone());
            self.coloured = None;
            if let Some(v) = tree.get_mut::<TreeView>(view) {
                v.set_tree(o.tree);
                v.set_node_icons(o.icons);
                v.set_node_marks(o.marks);
                v.expand_all();
                if let Some(n) = here {
                    v.select_node(n);
                }
            }
            tree.invalidate(tree.frame(view));
            self.shown = Some(key);
            self.built = Some(Instant::now());
            self.selected = here;
            return;
        }
        // Symbols changed against version control (S19), coloured again
        // when the changes do.
        if self.coloured.as_deref() != Some(e.change_markers())
            && let Some(paths) = &self.paths
        {
            let changes = e.change_markers().to_vec();
            let colors = vcs_colors(paths, &self.lines, &changes);
            self.coloured = Some(changes);
            if let Some(v) = tree.get_mut_quiet::<TreeView>(view)
                && v.set_colors(colors)
            {
                tree.invalidate(tree.frame(view));
            }
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        // Follow the caret.
        let caret = {
            let rope = e.buffer.rope();
            rope.char_to_byte(e.buffer.caret().min(rope.len_chars()))
        };
        let rope = e.buffer.rope().clone();
        let here = syntax
            .symbols_at(primary, &rope, caret)
            .last()
            .and_then(|s| self.starts.iter().skip(1).position(|&st| st == s.start))
            .map(|i| i as u32 + 1);
        if here != self.selected {
            self.selected = here;
            if let (Some(n), Some(v)) = (here, tree.get_mut::<TreeView>(view)) {
                v.select_node(n);
            }
            tree.invalidate(tree.frame(view));
        }
    }

    /// The tree, or the "Nothing to show" note in its place.
    fn show_empty(&self, tree: &mut WidgetTree, view: WidgetId, empty: bool) {
        let Some(note) = self.empty.get() else { return };
        if tree.is_hidden(note) != empty {
            return;
        }
        tree.set_hidden(note, !empty);
        tree.set_hidden(view, empty);
        tree.set_needs_layout();
    }

    pub fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    /// The File Structure popup (⌘F12) for the active file, centred near
    /// the top of a `window_width` window, its tree focused (type to
    /// search in it).
    pub fn open_popup(
        &mut self,
        tree: &mut WidgetTree,
        syntax: &Syntax,
        (editor, primary, path): (WidgetId, WidgetId, &Path),
        window_width: f32,
        icon: &dyn Fn(&str, Option<&str>) -> Option<oxide_render::Icon>,
        file_icon: &oxide_render::Icon,
    ) {
        self.close_popup(tree);
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let mut o = outline(syntax, primary, e, path, icon, file_icon);
        arrange(&mut o, self.arrangement);
        self.popup_full = Some(o.tree.clone());
        self.popup_query.clear();
        let caret = {
            let rope = e.buffer.rope();
            rope.char_to_byte(e.buffer.caret().min(rope.len_chars()))
        };
        let here = node_at(&o, syntax, primary, e, caret);
        *self.popup_targets.borrow_mut() = (path.to_path_buf(), o.at.clone());
        let chosen = self.chosen.clone();
        let mut view = tree_view(&o, move |n| chosen.set(Some(n)));
        if let Some(n) = here {
            view.select_node(n);
        }
        const W: f32 = 520.0;
        const H: f32 = 440.0;
        let x = ((window_width - W) / 2.0).max(0.0).round();
        let overlay = tree.show_overlay(
            Popup::default(),
            oxide_render::Rect::new(x, 80.0, W, 0.0),
            OverlayOptions {
                placement: Placement::Below,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let pad = taffy::LengthPercentage::length(6.0);
        let column = tree.add_child(
            overlay,
            Panel::new(taffy::Style {
                flex_direction: taffy::FlexDirection::Column,
                size: taffy::Size {
                    width: taffy::Dimension::length(W),
                    height: taffy::Dimension::length(H),
                },
                padding: taffy::Rect {
                    left: pad,
                    right: pad,
                    top: pad,
                    bottom: pad,
                },
                gap: taffy::Size {
                    width: pad,
                    height: pad,
                },
                ..Default::default()
            }),
        );
        tree.add_child(column, Label::new("File Structure").bold());
        let id = tree.add_child(column, view);
        tree.set_focus(Some(id));
        self.popup = Some((overlay, id));
    }

    /// Sorted or filtered differently (S23): built again on the next sync.
    pub fn rearranged(&mut self) {
        self.shown = None;
        self.built = None;
    }

    /// Each frame with the popup open (S23): narrowed to what's typed.
    pub fn sync_popup(&mut self, tree: &mut WidgetTree) {
        let Some((_, view)) = self.popup else {
            return;
        };
        if !self.narrow {
            return;
        }
        let q = tree
            .get_mut_quiet::<TreeView>(view)
            .and_then(|v| v.search.as_ref().map(|s| s.text.clone()))
            .unwrap_or_default();
        if q == self.popup_query {
            return;
        }
        self.popup_query = q.clone();
        let Some(full) = &self.popup_full else {
            return;
        };
        let t = narrowed(full, &q);
        if let Some(v) = tree.get_mut::<TreeView>(view) {
            v.set_tree(t);
            v.expand_all();
        }
        let f = tree.frame(view);
        tree.invalidate(f);
    }

    pub fn close_popup(&mut self, tree: &mut WidgetTree) {
        if let Some((overlay, _)) = self.popup.take() {
            tree.close_overlay(overlay);
        }
        self.chosen.set(None);
    }

    /// A symbol chosen in the popup: where it is (the popup closes). Also
    /// notices the popup closed by a click outside.
    pub fn take_chosen(&mut self, tree: &mut WidgetTree) -> Option<(PathBuf, (u32, u32))> {
        if let Some((overlay, _)) = self.popup
            && !tree.is_overlay(overlay)
        {
            self.popup = None;
        }
        let n = self.chosen.take()?;
        self.close_popup(tree);
        let (path, at) = &*self.popup_targets.borrow();
        let pos = at.get(n as usize).copied().filter(|_| n > 0)?;
        Some((path.clone(), pos))
    }
}

impl crate::Workbench {
    /// The Structure window's switches shown on or off as the settings
    /// have them (S23).
    pub(crate) fn sync_structure_switches(&mut self, tree: &mut WidgetTree) {
        let a = self.structure.arrangement;
        let on = [a.alphabetical, a.by_visibility, a.fields, a.non_public];
        let Some((_, _, kinds, bars)) = self
            .tool_controls
            .iter()
            .find(|(action, ..)| action.as_str() == "toolwindow.structure")
        else {
            return;
        };
        for (k, kind) in kinds.iter().enumerate() {
            let crate::ControlKind::Custom(action) = kind else {
                continue;
            };
            let Some(i) = SWITCHES.iter().position(|(s, ..)| s == action) else {
                continue;
            };
            if let Some(&bar) = bars.get(k)
                && let Some(b) = tree.get_mut_quiet::<oxide_ui::kit::widgets::IconBar>(bar)
                && let Some(r) = b.set_on(0, on[i])
            {
                tree.invalidate(r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sorting and filtering (S23): by name, by visibility, without
    /// fields or non-public members; narrowed to matches and their
    /// parents.
    #[test]
    fn the_structure_sorts_filters_and_narrows() {
        use oxide_syntax::Visibility::{Private, Public};
        let node = |name: &str, parent: u32, children: Vec<u32>| Node {
            name: name.into(),
            parent,
            children,
            is_dir: false,
            depth: 1,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        };
        // file: zeta (pub fn), Item (struct: id field, private helper()),
        // alpha (private fn).
        let base = || Outline {
            tree: FileTree {
                root: PathBuf::from("/p/a.rs"),
                nodes: vec![
                    node("a.rs", 0, vec![1, 2, 5]),
                    node("zeta()", 0, vec![]),
                    node("Item", 0, vec![3, 4]),
                    node("id", 2, vec![]),
                    node("helper()", 2, vec![]),
                    node("alpha()", 0, vec![]),
                ],
                mounts: Vec::new(),
            },
            icons: vec![None; 6],
            marks: vec![None; 6],
            at: vec![(0, 0); 6],
            starts: vec![0; 6],
            lines: vec![(0, 0); 6],
            kinds: vec![
                "",
                "function_item",
                "struct_item",
                "field_declaration",
                "function_item",
                "function_item",
            ],
            vis: vec![
                None,
                Some(Public),
                Some(Public),
                Some(Public),
                Some(Private),
                Some(Private),
            ],
        };
        let names = |o: &Outline, n: usize| -> Vec<String> {
            o.tree.nodes[n]
                .children
                .iter()
                .map(|&c| o.tree.nodes[c as usize].name.to_string())
                .collect()
        };
        let mut o = base();
        arrange(&mut o, Arrangement::default());
        assert_eq!(names(&o, 0), ["zeta()", "Item", "alpha()"], "as written");
        let mut o = base();
        arrange(
            &mut o,
            Arrangement {
                alphabetical: true,
                ..Default::default()
            },
        );
        assert_eq!(names(&o, 0), ["alpha()", "Item", "zeta()"]);
        let mut o = base();
        arrange(
            &mut o,
            Arrangement {
                by_visibility: true,
                alphabetical: true,
                ..Default::default()
            },
        );
        assert_eq!(
            names(&o, 0),
            ["Item", "zeta()", "alpha()"],
            "public first, by name within"
        );
        let mut o = base();
        arrange(
            &mut o,
            Arrangement {
                fields: false,
                non_public: false,
                ..Default::default()
            },
        );
        assert_eq!(names(&o, 0), ["zeta()", "Item"]);
        assert!(names(&o, 2).is_empty(), "no field, no private helper");
        let t = narrowed(&base().tree, "help");
        let kids: Vec<u32> = t.nodes[0].children.clone();
        assert_eq!(kids, [2], "Item, for its helper()");
        assert_eq!(t.nodes[2].children, [4]);
    }

    /// VCS colours (S19): a symbol all added, one with a change in it,
    /// one with a deletion inside, one untouched.
    #[test]
    fn symbols_take_their_changes_colours() {
        use oxide_editor::{ChangeKind, ChangeMarker};
        let node = |name: &str, parent| Node {
            name: name.into(),
            parent,
            children: Vec::new(),
            is_dir: false,
            depth: 1,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        };
        let mut nodes = vec![
            node("f.rs", 0),
            node("new", 0),
            node("edited", 0),
            node("cut", 0),
            node("same", 0),
        ];
        nodes[0].children = vec![1, 2, 3, 4];
        let t = FileTree {
            root: PathBuf::from("/p/f.rs"),
            nodes,
            mounts: Vec::new(),
        };
        let lines = [(0, usize::MAX), (0, 3), (5, 9), (11, 14), (16, 20)];
        let m = |lines: std::ops::Range<usize>, kind| ChangeMarker {
            lines,
            kind,
            staged: false,
            whitespace: false,
        };
        let changes = [
            m(0..4, ChangeKind::Added),
            m(7..8, ChangeKind::Modified),
            m(12..12, ChangeKind::Deleted),
        ];
        let c = vcs_colors(&t, &lines, &changes);
        let get = |n: &str| c.get(n).map(|p| p.get());
        assert_eq!(get("new"), Some(oxide_ui::theme::VCS_ADDED.get()));
        assert_eq!(get("edited"), Some(oxide_ui::theme::VCS_MODIFIED.get()));
        assert_eq!(get("cut"), Some(oxide_ui::theme::VCS_MODIFIED.get()));
        assert_eq!(get("same"), None);
    }

    /// A tab with no structure (a chat; none at all) shows "Nothing to
    /// show" instead of the last file's tree (D-315).
    #[test]
    fn a_tab_without_structure_says_so() {
        let mut tree = WidgetTree::new();
        let mut s = Structure::default();
        let tw = s.tool_window();
        let host = (tw.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(host);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 400.0), 1.0, &mut text);
        let (view, note) = (s.view.get().unwrap(), s.empty.get().unwrap());
        let syntax = Syntax::new(Vec::new());
        let icon = |_: &str, _: Option<&str>| None;
        let file_icon = |n: &str| oxide_ui::icons::for_file(n).clone();
        // A chat's tab: its widget isn't an editor.
        let chat = tree.add(Panel::new(Default::default()));
        let active = Some((chat, chat, PathBuf::from("chat")));
        s.sync(&mut tree, &syntax, active, &icon, &file_icon);
        assert!(!tree.is_hidden(note) && tree.is_hidden(view));
        // A file: its tree again.
        let editor = tree.add(EditorView::new(
            "fn a() {}\n",
            None,
            Box::new(|_| Vec::new()),
        ));
        let active = Some((editor, editor, PathBuf::from("/p/a.rs")));
        s.sync(&mut tree, &syntax, active, &icon, &file_icon);
        assert!(tree.is_hidden(note) && !tree.is_hidden(view));
        // No tab at all.
        s.sync(&mut tree, &syntax, None, &icon, &file_icon);
        assert!(!tree.is_hidden(note));
    }
}
