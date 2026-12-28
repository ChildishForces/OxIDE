//! A virtualized file tree with JetBrains-style speed search.
//!
//! - **Model** ([`FileTree`]): an arena of nodes, children sorted with
//!   directories first, then case-insensitive by name (like IntelliJ's
//!   Project view).
//! - **Rows**: the flattened list of *visible* nodes (ancestors expanded).
//!   Expanding splices a node's visible descendants in; collapsing drains
//!   them, so both are O(rows changed), not O(tree).
//! - **Painting** touches only rows inside the viewport; row labels are
//!   shaped once and cached by node id.
//! - **Speed search**: typing while the tree is focused opens a search
//!   field, selects the next matching row and highlights matches, like
//!   IntelliJ. Up/Down jump between matches; Esc closes.
//! - **Accessibility**: rows near the viewport are exposed as `TreeItem`s
//!   (D-024).
//! - It's a `kit` widget (ADR 0001) with precise damage: selection repaints
//!   two rows, scrolling moves pixels (`scroll_rect`), expand/collapse
//!   repaints from the toggled row down (D-051).

use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use accesskit::{Action as AkAction, Role};
use oxide_render::{Quad, Rect, ShapedLine, TextStyle};
use winit::event::WindowEvent;

use crate::anim::Momentum;
use crate::kit::widgets::scrollbars::{BAR, Geometry, Scrollbars};
use crate::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

/// A row's height at the default density; `row_height()` is the current.
pub const ROW_HEIGHT: f32 = 24.0;

/// A row's height now: 24 px, 22 in compact mode (D-188).
pub fn row_height() -> f32 {
    theme::metrics().tree_row
}

pub const INDENT: f32 = 18.0;
/// Row layout (IntelliJ's New UI, D-112): the chevron at a row's indent,
/// the icon after it, then the name.
const LEFT: f32 = 8.0;
const ICON: f32 = 16.0;
const ICON_X: f32 = 18.0;
/// A working row's spinner, in its icon's place (D-1039): the tabs' size
/// and a little more, in a 16 px slot.
const SPINNER: f32 = 14.0;
/// A row's state dot on its icon's corner, and the ring round it.
const DOT: f32 = 7.0;
/// A tile's corner radius and its letters' size (`NodeTile`): the title
/// bar's project tile, at the icon's size.
const TILE_RADIUS: f32 = 4.0;
const TILE_FONT: f32 = 7.5;
const DOT_RING: f32 = 1.5;
const LABEL_X: f32 = ICON_X + ICON + 6.0;
/// What a checkable tree's box adds before the icon (D-436).
const CHECK_W: f32 = 22.0;
/// What a mark after the icon adds before the label (D-233).
const MARK_W: f32 = 14.0;
/// The selection: a rounded highlight inset from the edges.
const SELECTION_FOCUSED: crate::theme::Token = theme::TREE_SELECTION;
const SELECTION_UNFOCUSED: crate::theme::Token = theme::TREE_SELECTION_INACTIVE;
/// A folder a dragged row would go into (D-248): IntelliJ's accent.
const DROP_EDGE: crate::theme::Token = theme::DROP_EDGE;
const DROP_FILL: crate::theme::Token = theme::DROP_FILL;
/// Between detail columns, and from the last one to the view's right
/// edge (clear of the scrollbar) (D-253).
const DETAIL_GAP: f32 = 16.0;
/// Between a detail's lead and the rest (`"↗\t13"`: the arrow, then the
/// count; D-437).
const DETAIL_LEAD_GAP: f32 = 2.0;
const DETAIL_RIGHT: f32 = 14.0;
/// A label cut off by the detail columns fades out over its last this
/// many px before them (D-1082); one cut by the view's edge doesn't.
const DETAIL_FADE: f32 = 24.0;
/// How far the mouse moves with the button down before a row drags.
const DRAG_START: f32 = 4.0;
/// A drag's picture (`DragPicture`): the most rows it lists, its sides'
/// padding, and the widest a name gets before it fades out.
const DRAG_ROWS: usize = 10;
const DRAG_PAD: f32 = 8.0;
const DRAG_NAME_MAX: f32 = 320.0;

/// Where node `id`'s details start, the columns (`widths`) starting at
/// `dl`: at its first column with text (D-1092), `None` without any.
fn row_details_left(
    details: &[Option<Vec<String>>],
    widths: &[f32],
    id: u32,
    dl: f32,
) -> Option<f32> {
    let cols = details.get(id as usize)?.as_ref()?;
    let first = cols.iter().position(|t| !t.is_empty())?;
    let skipped = &widths[..first.min(widths.len())];
    Some(dl + skipped.iter().map(|w| w + DETAIL_GAP).sum::<f32>())
}

/// A row's icon: given its name and whether it's a folder.
pub type IconFor = Box<dyn Fn(&str, bool) -> Option<oxide_render::Icon>>;
const SEARCH_HEIGHT: f32 = 26.0;

/// What a folder is to its project (IntelliJ's Mark Directory as, D-382).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FolderKind {
    Sources,
    TestSources,
    Resources,
    TestResources,
    GeneratedSources,
    /// Build output and the like: shown, but left out of search and
    /// indexing; its contents are read only when it's expanded.
    Excluded,
}

impl FolderKind {
    pub const ALL: [FolderKind; 6] = [
        FolderKind::Sources,
        FolderKind::TestSources,
        FolderKind::Resources,
        FolderKind::TestResources,
        FolderKind::GeneratedSources,
        FolderKind::Excluded,
    ];

    pub fn icon(self) -> &'static oxide_render::Icon {
        match self {
            FolderKind::Sources => crate::icons::source_root(),
            FolderKind::TestSources => crate::icons::test_root(),
            FolderKind::Resources => crate::icons::resources_root(),
            FolderKind::TestResources => crate::icons::test_resources_root(),
            FolderKind::GeneratedSources => crate::icons::generated_source(),
            FolderKind::Excluded => crate::icons::exclude_root(),
        }
    }

    /// As Mark Directory as names it.
    pub fn title(self) -> &'static str {
        match self {
            FolderKind::Sources => "Sources Root",
            FolderKind::TestSources => "Test Sources Root",
            FolderKind::Resources => "Resources Root",
            FolderKind::TestResources => "Test Resources Root",
            FolderKind::GeneratedSources => "Generated Sources Root",
            FolderKind::Excluded => "Excluded",
        }
    }

    /// Its name in saved state.
    pub fn key(self) -> &'static str {
        match self {
            FolderKind::Sources => "sources",
            FolderKind::TestSources => "test-sources",
            FolderKind::Resources => "resources",
            FolderKind::TestResources => "test-resources",
            FolderKind::GeneratedSources => "generated-sources",
            FolderKind::Excluded => "excluded",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }
}

/// Finds a folder's kind from its name and the names beside it (a
/// profile's: `src` beside a package manifest is a sources root). No disk.
pub type KindOf = fn(name: &str, siblings: &[&str]) -> Option<FolderKind>;

/// How a folder's entries are ordered (S22: the Project view's Sort By).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Name,
    /// By extension, then name.
    Type,
    /// The most recently changed first.
    Modified,
}

/// A symbol in a file (S22: the Project view's Show Members): its label,
/// line (0-based), icon and the symbols inside it.
#[derive(Clone)]
pub struct Member {
    pub label: String,
    pub line: u32,
    pub icon: Option<oxide_render::Icon>,
    pub children: Vec<Member>,
}

/// A file's members, read when it's expanded (S22): which files have
/// them (by name), and reading them.
#[derive(Clone)]
pub struct MembersOf {
    pub applies: std::sync::Arc<dyn Fn(&str) -> bool + Send + Sync>,
    pub read: ReadMembers,
}

/// Reads a file's members (S22).
pub type ReadMembers = std::sync::Arc<dyn Fn(&Path) -> Vec<Member> + Send + Sync>;

/// A member opened (S22): its file and line.
type OnOpenMember = Box<dyn FnMut(&mut EventCx, PathBuf, u32)>;

/// A member node's own (S22): its line in its file, and its icon.
#[derive(Clone)]
pub struct MemberInfo {
    pub line: u32,
    pub icon: Option<oxide_render::Icon>,
}

/// File nesting's rule (S22, IntelliJ's File Nesting): files named
/// `base` + one of `children` go under the file `base` + `parent` beside
/// them (`.js` holds `.js.map`; `Cargo.toml` holds `Cargo.lock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestingRule {
    pub parent: String,
    pub children: Vec<String>,
}

/// How a project's folders are read (D-382).
#[derive(Clone, Default)]
pub struct ScanRules {
    /// Never shown (`.git`): folder names.
    pub hidden: Vec<String>,
    /// Shown as excluded, their contents read only when expanded: folder
    /// names anywhere, or paths from the root written `/a/b`.
    pub excluded: Vec<String>,
    /// Folder extensions listed as items without their contents (macOS
    /// bundles a tool treats as one file, D-336).
    pub bundles: Vec<String>,
    /// Profiles' kinds, asked in turn.
    pub kind_of: Vec<KindOf>,
    /// The user's marks, by path from the root (`a/b`): a kind, or `None`
    /// to unmark a folder a profile would mark. Over everything else.
    pub marks: std::collections::BTreeMap<String, Option<FolderKind>>,
    /// Ignored names (D-732, IntelliJ's Ignored Files and Folders): files
    /// and folders never shown, `*` and `?` wildcards (`*.pyc`).
    pub ignored: Vec<String>,
    /// The order of a folder's entries (S22).
    pub sort: SortBy,
    /// Folders among the files rather than first (S22: Folders Always on
    /// Top turned off).
    pub folders_mixed: bool,
    /// Excluded folders left out (S22: Show Excluded Files turned off).
    pub hide_excluded: bool,
    /// File nesting (S22); none: off.
    pub nesting: Vec<NestingRule>,
    /// Files' members under them (S22); `None`: off.
    pub members: Option<MembersOf>,
}

/// Whether `name` matches `pattern`: `*` any run of characters, `?` any
/// one (ignored names, D-732).
pub fn name_glob(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

impl ScanRules {
    /// Whether a file or folder called `name` is ignored (D-732).
    pub fn is_ignored(&self, name: &str) -> bool {
        self.ignored.iter().any(|p| name_glob(p, name))
    }

    /// A folder's kind: marked, else excluded, else a profile's.
    fn kind(&self, rel: &str, name: &str, siblings: &[&str]) -> Option<FolderKind> {
        if let Some(m) = self.marks.get(rel) {
            return *m;
        }
        let excluded = self.excluded.iter().any(|x| match x.strip_prefix('/') {
            Some(p) => p == rel,
            None => x == name,
        });
        if excluded {
            return Some(FolderKind::Excluded);
        }
        self.kind_of.iter().find_map(|f| f(name, siblings))
    }

    fn is_bundle(&self, name: &str) -> bool {
        name.rsplit_once('.')
            .is_some_and(|(_, ext)| self.bundles.iter().any(|b| b == ext))
    }
}

/// A folder's entries in the rules' order (S22): folders first unless
/// mixed, then by name, type or time changed.
fn sort_entries(e: &mut [(String, bool, Option<std::time::SystemTime>)], rules: &ScanRules) {
    e.sort_by(|a, b| entry_order((&a.0, a.1, a.2), (&b.0, b.1, b.2), rules));
}

/// Two entries' order (S22): name, whether a folder, time changed.
fn entry_order(
    a: (&str, bool, Option<std::time::SystemTime>),
    b: (&str, bool, Option<std::time::SystemTime>),
    rules: &ScanRules,
) -> std::cmp::Ordering {
    let ext = |n: &str| match n.rsplit_once('.') {
        Some((b, x)) if !b.is_empty() => x.to_lowercase(),
        _ => String::new(),
    };
    let dirs = if rules.folders_mixed {
        std::cmp::Ordering::Equal
    } else {
        b.1.cmp(&a.1)
    };
    let by = match rules.sort {
        SortBy::Name => std::cmp::Ordering::Equal,
        SortBy::Type => ext(a.0).cmp(&ext(b.0)),
        SortBy::Modified => b.2.cmp(&a.2),
    };
    dirs.then(by)
        .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
}

/// The badges of `tree`'s node `id`.
fn badges_of<'a>(badges: &'a HashMap<String, Vec<Badge>>, tree: &FileTree, id: u32) -> &'a [Badge] {
    if badges.is_empty() {
        return &[];
    }
    badges.get(&tree.path(id)).map_or(&[], Vec::as_slice)
}

/// A small icon after a row's name ([`TreeView::set_badges`]).
#[derive(Clone, PartialEq)]
pub struct Badge {
    pub icon: oxide_render::Icon,
    /// What it says, as the row's tooltip and in its accessible
    /// description; may be empty.
    pub text: String,
}

/// A row's state, shown by its icon (D-1039; `TreeView::set_node_states`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeState {
    /// A spinner in the icon's place (it's working).
    pub spinning: bool,
    /// A dot in this colour on the icon's top right corner (it waits
    /// for you, as a tab's attention dot).
    pub dot: Option<theme::Paint>,
    /// What the state is, in words: the icon's tooltip and the row's
    /// accessible description ("" for none).
    pub text: String,
}

/// A tile in a row's icon's place (`TreeView::set_node_tiles`): a few
/// letters on a colour, as the title bar's and the welcome screen's
/// project tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeTile {
    /// What it says (a project's initials).
    pub text: String,
    /// Its colour; the letters are in `PROJECT_ICON_TEXT`.
    pub fill: theme::Paint,
}

#[derive(Clone)]
pub struct Node {
    pub name: Box<str>,
    pub parent: u32,
    pub children: Vec<u32>,
    pub is_dir: bool,
    pub depth: u16,
    /// A folder's kind (D-382).
    pub kind: Option<FolderKind>,
    /// A folder whose contents haven't been read yet (an excluded one's),
    /// or a file whose members haven't (S22): [`FileTree::load`] reads
    /// them when it's expanded.
    pub unloaded: bool,
    /// A symbol of the file above it, not a file (S22: Show Members).
    pub member: Option<Box<MemberInfo>>,
    /// A file shown under another file beside it (S22: File Nesting),
    /// whose path leaves that file out.
    pub nested: bool,
}

impl Node {
    /// Whether it opens to show what's under it: a folder, or a file with
    /// nested files or members (S22), or a node given children.
    pub fn expands(&self) -> bool {
        self.is_dir || self.unloaded || !self.children.is_empty()
    }
}

#[derive(Clone)]
pub struct FileTree {
    pub root: PathBuf,
    /// `nodes[0]` is the root.
    pub nodes: Vec<Node>,
    /// Folders from elsewhere shown after the root, at its level (S12:
    /// Scratches and Consoles): their top nodes and the folders they
    /// stand for. A node under one has an absolute [`path`](Self::path),
    /// so `root.join(path)` is still its place on disk.
    pub mounts: Vec<(u32, PathBuf)>,
}

impl FileTree {
    /// Scan `root` recursively. Symlinks are listed but not followed.
    pub fn scan(root: &Path) -> io::Result<Self> {
        Self::scan_with(root, &[])
    }

    /// Like [`FileTree::scan`], leaving out directories named in `exclude`
    /// altogether (`.git`). An entry `*.ext` lists folders with that
    /// extension as items, without their contents: macOS bundles a tool
    /// treats as one file (D-336). See [`FileTree::scan_rules`] for
    /// excluded folders that show.
    pub fn scan_with(root: &Path, exclude: &[&str]) -> io::Result<Self> {
        let rules = ScanRules {
            hidden: exclude
                .iter()
                .filter(|e| !e.starts_with("*."))
                .map(|e| e.to_string())
                .collect(),
            bundles: exclude
                .iter()
                .filter_map(|e| e.strip_prefix("*."))
                .map(str::to_string)
                .collect(),
            ..Default::default()
        };
        Self::scan_rules(root, &rules)
    }

    /// `root`'s first level only (D-436): its folders read as they're
    /// opened (`TreeView` loads them), for a tree of a whole repository
    /// shown at once (a dialog's), which can't wait for a full scan.
    pub fn scan_shallow(root: &Path, rules: &ScanRules) -> io::Result<Self> {
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut tree = Self {
            root: root.to_path_buf(),
            nodes: vec![Node {
                name: name.into(),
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
        tree.read_dir(0, rules, false);
        Ok(tree)
    }

    /// Scan `root` with `rules` (D-382): hidden folders left out, every
    /// folder given its kind, excluded ones listed but not read.
    pub fn scan_rules(root: &Path, rules: &ScanRules) -> io::Result<Self> {
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let nodes = vec![Node {
            name: name.into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }];
        let mut tree = Self {
            root: root.to_path_buf(),
            nodes,
            mounts: Vec::new(),
        };
        let mut stack = vec![0u32];
        while let Some(id) = stack.pop() {
            stack.extend(tree.read_dir(id, rules, true));
        }
        Ok(tree)
    }

    /// Read folder `id`'s entries into the tree; returns its subfolders to
    /// read in turn (none inside an excluded folder: those wait, `loaded`
    /// false). `recurse` false reads one level only.
    fn read_dir(&mut self, id: u32, rules: &ScanRules, recurse: bool) -> Vec<u32> {
        let rel = self.path(id);
        let dir = if id == 0 {
            self.root.clone()
        } else {
            self.root.join(&rel)
        };
        // Mounted folders' kinds aren't the project's.
        let mounted = self.is_mounted(id);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut listed: Vec<(String, bool, Option<std::time::SystemTime>)> = entries
            .filter_map(Result::ok)
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let is_dir = e.file_type().is_ok_and(|t| t.is_dir()) && !rules.is_bundle(&name);
                let modified = (rules.sort == SortBy::Modified)
                    .then(|| e.metadata().and_then(|m| m.modified()).ok())
                    .flatten();
                (name, is_dir, modified)
            })
            .filter(|(name, is_dir, _)| {
                !(*is_dir && rules.hidden.iter().any(|h| h == name)) && !rules.is_ignored(name)
            })
            .collect();
        sort_entries(&mut listed, rules);
        let children: Vec<(String, bool)> = listed.into_iter().map(|(n, d, _)| (n, d)).collect();
        let names: Vec<&str> = children.iter().map(|(n, _)| n.as_str()).collect();
        // Inside an excluded folder nothing is read ahead.
        let inside_excluded = {
            let mut p = id;
            let mut ex = false;
            loop {
                if self.nodes[p as usize].kind == Some(FolderKind::Excluded) {
                    ex = true;
                    break;
                }
                if p == 0 {
                    break;
                }
                p = self.nodes[p as usize].parent;
            }
            ex
        };
        let depth = self.nodes[id as usize].depth + 1;
        let mut next = Vec::new();
        for (name, is_dir) in &children {
            let child = self.nodes.len() as u32;
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let kind = (*is_dir && !mounted)
                .then(|| rules.kind(&child_rel, name, &names))
                .flatten();
            // Show Excluded Files off (S22): not listed at all.
            if rules.hide_excluded && kind == Some(FolderKind::Excluded) {
                continue;
            }
            let unloaded = if *is_dir {
                inside_excluded || kind == Some(FolderKind::Excluded) || !recurse
            } else {
                // Its members, read when it's expanded (S22).
                rules.members.as_ref().is_some_and(|m| (m.applies)(name))
            };
            if *is_dir && !unloaded {
                next.push(child);
            }
            self.nodes.push(Node {
                name: name.as_str().into(),
                parent: id,
                children: Vec::new(),
                is_dir: *is_dir,
                depth,
                kind,
                unloaded,
                member: None,
                nested: false,
            });
            self.nodes[id as usize].children.push(child);
        }
        self.nodes[id as usize].unloaded = false;
        self.nest(id, &rules.nesting);
        next
    }

    /// File nesting (S22): `id`'s files a rule puts under a file beside
    /// them moved there, in their order.
    fn nest(&mut self, id: u32, rules: &[NestingRule]) {
        if rules.is_empty() {
            return;
        }
        let kids = self.nodes[id as usize].children.clone();
        let files: HashMap<&str, u32> = kids
            .iter()
            .filter(|&&c| !self.nodes[c as usize].is_dir)
            .map(|&c| (&*self.nodes[c as usize].name, c))
            .collect();
        let mut moves: Vec<(u32, u32)> = Vec::new();
        for &c in &kids {
            let n = &self.nodes[c as usize];
            if n.is_dir {
                continue;
            }
            let holder = rules.iter().find_map(|r| {
                r.children.iter().find_map(|suffix| {
                    let base = n.name.strip_suffix(suffix.as_str())?;
                    let parent = format!("{base}{}", r.parent);
                    files.get(parent.as_str()).copied().filter(|&p| p != c)
                })
            });
            if let Some(p) = holder {
                moves.push((c, p));
            }
        }
        // One level, as IntelliJ's: a file that's nested holds nothing,
        // so what it would hold goes to its own holder (`a.js.map` under
        // `a.ts` when `a.js` is there too).
        let holder: HashMap<u32, u32> = moves.iter().copied().collect();
        for (c, mut p) in moves {
            for _ in 0..8 {
                match holder.get(&p) {
                    Some(&q) if q != c => p = q,
                    _ => break,
                }
            }
            if holder.contains_key(&p) || p == c {
                continue;
            }
            self.nodes[id as usize].children.retain(|&k| k != c);
            self.nodes[c as usize].parent = p;
            self.nodes[c as usize].nested = true;
            self.nodes[c as usize].depth = self.nodes[p as usize].depth + 1;
            self.nodes[p as usize].children.push(c);
        }
    }

    /// The tree without the files and folders `drop` names (by name and
    /// whether a folder), and what's in them (ignored names, D-732):
    /// ids change, the order stays.
    pub fn pruned(&self, drop: &dyn Fn(&str, bool) -> bool) -> Self {
        let keep: Vec<bool> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| i == 0 || !drop(&n.name, n.is_dir))
            .collect();
        self.retain_ids(&keep)
    }

    /// The tree with only the files `keep` takes (by path from the root)
    /// and the folders holding them (a scope's view of the project,
    /// D-735). Folders not read (excluded) go.
    pub fn keeping(&self, keep: &dyn Fn(&str) -> bool) -> Self {
        let n = self.nodes.len();
        let mut paths: Vec<String> = vec![String::new(); n];
        let mut kept = vec![false; n];
        // Parents come before their children.
        for i in 1..n {
            let node = &self.nodes[i];
            let parent = &paths[node.parent as usize];
            paths[i] = if parent.is_empty() {
                node.name.to_string()
            } else {
                format!("{parent}/{}", node.name)
            };
            kept[i] = !node.is_dir && keep(&paths[i]);
        }
        for i in (1..n).rev() {
            if kept[i] {
                kept[self.nodes[i].parent as usize] = true;
            }
        }
        kept[0] = true;
        self.retain_ids(&kept)
    }

    /// The tree with the nodes `keep` says (by id; a dropped one's
    /// children go with it).
    /// The tree arranged by `rules`' order, nesting, excluded folders
    /// and members (S22), in memory: for one read before they were known
    /// (the window's first scan). Members already read stay.
    pub fn arrange(&mut self, rules: &ScanRules) {
        if rules.hide_excluded
            && self
                .nodes
                .iter()
                .any(|n| n.kind == Some(FolderKind::Excluded))
        {
            let keep: Vec<bool> = self
                .nodes
                .iter()
                .map(|n| n.kind != Some(FolderKind::Excluded))
                .collect();
            // Mounted folders would be lost: they come later anyway.
            if self.mounts.is_empty() {
                *self = self.retain_ids(&keep);
            }
        }
        for id in 0..self.nodes.len() as u32 {
            let n = &self.nodes[id as usize];
            if !n.is_dir || n.unloaded {
                continue;
            }
            // Nested files back beside their holders, to be nested again.
            let kids = n.children.clone();
            let mut all: Vec<u32> = Vec::new();
            for c in kids {
                all.push(c);
                let held: Vec<u32> = self.nodes[c as usize]
                    .children
                    .iter()
                    .copied()
                    .filter(|&k| self.nodes[k as usize].nested)
                    .collect();
                self.nodes[c as usize]
                    .children
                    .retain(|k| !held.contains(k));
                for k in held {
                    self.nodes[k as usize].nested = false;
                    self.nodes[k as usize].parent = id;
                    self.nodes[k as usize].depth = self.nodes[id as usize].depth + 1;
                    all.push(k);
                }
            }
            let dir = self.root.join(self.path(id));
            let time = |name: &str| {
                (rules.sort == SortBy::Modified)
                    .then(|| {
                        std::fs::metadata(dir.join(name))
                            .and_then(|m| m.modified())
                            .ok()
                    })
                    .flatten()
            };
            let mut keyed: Vec<(u32, Option<std::time::SystemTime>)> = all
                .iter()
                .map(|&c| (c, time(&self.nodes[c as usize].name)))
                .collect();
            keyed.sort_by(|a, b| {
                let (x, y) = (&self.nodes[a.0 as usize], &self.nodes[b.0 as usize]);
                entry_order((&x.name, x.is_dir, a.1), (&y.name, y.is_dir, b.1), rules)
            });
            self.nodes[id as usize].children = keyed.into_iter().map(|k| k.0).collect();
            self.nest(id, &rules.nesting);
        }
        // Members to read when a file's expanded.
        if let Some(m) = &rules.members {
            for n in &mut self.nodes {
                if !n.is_dir && n.member.is_none() {
                    n.unloaded = n.unloaded || (m.applies)(&n.name);
                }
            }
        }
    }

    fn retain_ids(&self, keep: &[bool]) -> Self {
        let mut out = Self {
            root: self.root.clone(),
            nodes: vec![Node {
                children: Vec::new(),
                ..self.nodes[0].clone()
            }],
            mounts: Vec::new(),
        };
        // (old id, new parent id), depth first.
        let mut stack: Vec<(u32, u32)> = self.nodes[0]
            .children
            .iter()
            .rev()
            .map(|&c| (c, 0))
            .collect();
        while let Some((old, parent)) = stack.pop() {
            let n = &self.nodes[old as usize];
            if !keep[old as usize] {
                continue;
            }
            let id = out.nodes.len() as u32;
            out.nodes.push(Node {
                parent,
                children: Vec::new(),
                ..n.clone()
            });
            out.nodes[parent as usize].children.push(id);
            stack.extend(n.children.iter().rev().map(|&c| (c, id)));
        }
        out
    }

    /// Read an unloaded folder's contents (an excluded folder, expanded;
    /// D-382), one level. Returns whether anything was read.
    pub fn load(&mut self, id: u32, rules: &ScanRules) -> bool {
        let Some(n) = self.nodes.get(id as usize) else {
            return false;
        };
        if !n.unloaded {
            return false;
        }
        if !n.is_dir {
            // A file's members (S22).
            self.nodes[id as usize].unloaded = false;
            let Some(m) = &rules.members else {
                return true;
            };
            let members = (m.read)(&self.root.join(self.path(id)));
            self.add_members(id, members);
            return true;
        }
        self.read_dir(id, rules, false);
        true
    }

    /// `members` under node `id` (S22), and theirs under them.
    pub fn add_members(&mut self, id: u32, members: Vec<Member>) {
        let mut stack: Vec<(u32, Member)> = members.into_iter().rev().map(|m| (id, m)).collect();
        while let Some((parent, m)) = stack.pop() {
            let child = self.nodes.len() as u32;
            let depth = self.nodes[parent as usize].depth + 1;
            self.nodes.push(Node {
                name: m.label.into(),
                parent,
                children: Vec::new(),
                is_dir: false,
                depth,
                kind: None,
                unloaded: false,
                member: Some(Box::new(MemberInfo {
                    line: m.line,
                    icon: m.icon,
                })),
                nested: false,
            });
            self.nodes[parent as usize].children.push(child);
            stack.extend(m.children.into_iter().rev().map(|c| (child, c)));
        }
    }

    /// `id`'s child called `name`: one of its own, or a file nested under
    /// one of its files (S22).
    fn child_named(&self, id: u32, name: &str) -> Option<u32> {
        let kids = &self.nodes[id as usize].children;
        kids.iter()
            .copied()
            .find(|&c| {
                *self.nodes[c as usize].name == *name && self.nodes[c as usize].member.is_none()
            })
            .or_else(|| {
                kids.iter()
                    .flat_map(|&c| self.nodes[c as usize].children.iter().copied())
                    .find(|&c| {
                        self.nodes[c as usize].nested && *self.nodes[c as usize].name == *name
                    })
            })
    }

    /// The node at `path` (absolute, under the root), if the tree has it
    /// (D-241: Select Opened File).
    pub fn find(&self, path: &Path) -> Option<u32> {
        // In a mounted folder (the deepest that holds it).
        if let Some((m, rel)) = self
            .mounts
            .iter()
            .filter_map(|(m, dir)| Some((*m, path.strip_prefix(dir).ok()?)))
            .max_by_key(|(m, _)| self.nodes[*m as usize].depth)
        {
            let mut id = m;
            for part in rel.components() {
                id = self.child_named(id, &part.as_os_str().to_string_lossy())?;
            }
            return Some(id);
        }
        let rel = path.strip_prefix(&self.root).ok()?;
        let mut id = 0u32;
        for part in rel.components() {
            id = self.child_named(id, &part.as_os_str().to_string_lossy())?;
        }
        Some(id)
    }

    /// Path of `id` relative to the root, `/`-separated. A member's is its
    /// file's, and a nested file's leaves out the file it's under (S22).
    pub fn path(&self, mut id: u32) -> String {
        let mut parts: Vec<&str> = Vec::new();
        // A member's: its file's.
        while id != 0 && self.nodes[id as usize].member.is_some() {
            id = self.nodes[id as usize].parent;
        }
        while id != 0 {
            // A mounted folder's: from its own place (absolute).
            if let Some((_, dir)) = self.mounts.iter().find(|(m, _)| *m == id) {
                let mut s = dir.to_string_lossy().into_owned();
                for p in parts.iter().rev() {
                    s.push('/');
                    s.push_str(p);
                }
                return s;
            }
            parts.push(&*self.nodes[id as usize].name);
            // A nested file's holder isn't in its path.
            let nested = self.nodes[id as usize].nested;
            id = self.nodes[id as usize].parent;
            if nested && id != 0 {
                id = self.nodes[id as usize].parent;
            }
        }
        parts.reverse();
        parts.join("/")
    }

    /// Show folder `dir` as `name` after the root, at its level (`under`
    /// `None`), or inside a node mounted before (S12: Scratches and
    /// Consoles ▸ Scratches): its contents read now (`read`), or none for
    /// a node that only holds other mounts. Returns its node.
    pub fn mount(
        &mut self,
        name: &str,
        dir: &Path,
        under: Option<u32>,
        read: bool,
        rules: &ScanRules,
    ) -> u32 {
        let id = self.nodes.len() as u32;
        let (parent, depth) = match under {
            Some(p) => (p, self.nodes[p as usize].depth + 1),
            None => (0, 0),
        };
        self.nodes.push(Node {
            name: name.into(),
            parent,
            children: Vec::new(),
            is_dir: true,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        if let Some(p) = under {
            self.nodes[p as usize].children.push(id);
        }
        self.mounts.push((id, dir.to_path_buf()));
        if read {
            let mut stack = vec![id];
            while let Some(n) = stack.pop() {
                stack.extend(self.read_dir(n, rules, true));
            }
        }
        id
    }

    /// A folder mounted unread (S25: a library under External
    /// Libraries): its contents read when it's expanded.
    pub fn mount_unloaded(
        &mut self,
        name: &str,
        dir: &Path,
        under: Option<u32>,
        rules: &ScanRules,
    ) -> u32 {
        let id = self.mount(name, dir, under, false, rules);
        self.nodes[id as usize].unloaded = true;
        id
    }

    /// The top nodes of mounted folders (those at the root's level).
    pub fn mount_tops(&self) -> impl Iterator<Item = u32> + '_ {
        self.mounts
            .iter()
            .map(|(m, _)| *m)
            .filter(|m| self.nodes[*m as usize].depth == 0)
    }

    /// Whether `id` is a mounted folder's node or under one.
    pub fn is_mounted(&self, mut id: u32) -> bool {
        while id != 0 {
            if self.mounts.iter().any(|(m, _)| *m == id) {
                return true;
            }
            id = self.nodes[id as usize].parent;
        }
        false
    }
}

/// Case-insensitive match of `query` in `name`, returning matched byte
/// ranges. A contiguous match wins; otherwise a greedy subsequence (so
/// "trv" matches "TreeView"). Empty query matches nothing.
#[allow(clippy::single_range_in_vec_init)] // a list of ranges that may have one element
pub fn match_ranges(name: &str, query: &str) -> Option<Vec<Range<usize>>> {
    if query.is_empty() {
        return None;
    }
    let chars: Vec<(usize, char)> = name
        .char_indices()
        .map(|(i, c)| (i, c.to_lowercase().next().unwrap_or(c)))
        .collect();
    let q: Vec<char> = query
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let byte_end = |i: usize| chars.get(i).map_or(name.len(), |&(b, _)| b);

    // Contiguous.
    if q.len() <= chars.len() {
        for start in 0..=chars.len() - q.len() {
            if chars[start..start + q.len()]
                .iter()
                .zip(&q)
                .all(|(&(_, c), &qc)| c == qc)
            {
                return Some(vec![chars[start].0..byte_end(start + q.len())]);
            }
        }
    }
    // Greedy subsequence, merging adjacent characters into one range.
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut qi = 0;
    for (i, &(b, c)) in chars.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            let end = byte_end(i + 1);
            match ranges.last_mut() {
                Some(r) if r.end == b => r.end = end,
                _ => ranges.push(b..end),
            }
            qi += 1;
        }
    }
    (qi == q.len()).then_some(ranges)
}

/// Query prepared once per edit for the allocation-free [`Query::matches`].
pub struct Query {
    lower: Vec<char>,
}

impl Query {
    pub fn new(query: &str) -> Self {
        Self {
            lower: query
                .chars()
                .map(|c| c.to_lowercase().next().unwrap_or(c))
                .collect(),
        }
    }

    /// Same acceptance as [`match_ranges`] (any contiguous match is also a
    /// subsequence), without computing ranges or allocating.
    pub fn matches(&self, name: &str) -> bool {
        if self.lower.is_empty() {
            return false;
        }
        let mut q = self.lower.iter();
        let mut want = q.next();
        for c in name.chars() {
            let Some(&w) = want else { break };
            let c = if c.is_ascii() {
                c.to_ascii_lowercase()
            } else {
                c.to_lowercase().next().unwrap_or(c)
            };
            if c == w {
                want = q.next();
            }
        }
        want.is_none()
    }
}

/// A tree's selected rows, by node: the main one (keys move from it), the
/// others, and where a ⇧-range starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowSelection {
    pub main: u32,
    pub others: Vec<u32>,
    pub anchor: Option<u32>,
}

pub struct TreeView {
    pub tree: FileTree,
    expanded: Vec<bool>,
    /// Visible node ids, in display order.
    rows: Vec<u32>,
    pub selected: usize,
    /// Logical px from the top of the rows.
    pub scroll: f32,
    /// Logical px scrolled sideways (D-227): rows wider than the view.
    pub scroll_x: f32,
    /// The widest row drawn so far (logical px from the view's left
    /// edge): only grows, so a vertical scroll never clamps `scroll_x`
    /// under a blit; a new tree starts it again.
    /// Its scrollbar (vertical only: rows don't scroll sideways, D-187).
    pub bars: Scrollbars,
    content_w: f32,
    momentum: Momentum,
    /// What pixel snapping dropped from the wheel's last steps (D-140).
    wheel_rest: crate::anim::SubpixelRest,
    /// Row labels shaped at `label_scale`, by node id.
    labels: HashMap<u32, ShapedLine>,
    label_scale: f32,
    pub search: Option<TextInput>,
    /// Whether the current query matches any row; updated on each edit so
    /// painting never scans all rows.
    search_matched: bool,
    /// When the search field's caret blink last restarted.
    blink_epoch: std::time::Instant,
    /// Whether the search field was last drawn focused (the tree and its
    /// window): the blink restarts when it becomes so, the window's
    /// return included, which sends the tree no `FocusGained`.
    search_drawn_focused: bool,
    /// Speed search looks in closed folders too, opening them to show a
    /// match (IntelliJ's Project view; `search_collapsed`, D-1797036983).
    search_collapsed: bool,
    /// The search opened folders to show its match since the last
    /// repaint: the rows below moved, so the whole view repaints.
    search_opened: bool,
    /// Bounds of the whole view (logical px), set by draw and events.
    pub bounds: Rect,
    style: TextStyle,
    label: String,
    /// Called with a file's absolute path when it's opened (Enter or
    /// double-click on a file; folders expand instead).
    on_open: Option<OpenCallback>,
    /// A file to open, set by `command` (which has no `EventCx`).
    pending_open: Option<u32>,
    /// A file to preview (D-587): clicked once (`false`) or Space
    /// (`true`), handed to `on_preview` after the event.
    on_preview: Option<PreviewCallback>,
    pending_preview: Option<(u32, bool)>,
    /// Open any node by its id instead (a symbol tree, D-218): Enter or a
    /// double-click opens nodes with children too.
    on_open_node: Option<OpenNodeCallback>,
    /// Unloaded nodes are filled by the owner, not read from disk (a call
    /// hierarchy, D-596): those expanded, for `take_loads`.
    owner_loads: bool,
    /// A member opened (S22).
    on_open_member: Option<OnOpenMember>,
    loads: Vec<u32>,
    /// A double-click opens a node with children rather than expanding
    /// it (its arrow still expands it): for trees whose parents are
    /// things to open themselves (a session and its subagents).
    double_click_opens: bool,
    /// A right-click on a row: its menu (D-244).
    on_menu: Option<MenuCallback>,
    /// The same, by node (D-896: trees not of files).
    on_menu_node: Option<NodeMenuCallback>,
    /// ⌫ or ⌦ pressed, not in speed search.
    on_delete: Option<DeleteCallback>,
    /// The selected node changed by input (D-433): a click, keys, or
    /// assistive technology.
    on_select: Option<OpenNodeCallback>,
    /// A row dropped on a folder (D-248): the row's file, the folder.
    on_drop: Option<DropCallback>,
    on_drop_out: Option<DropOutCallback>,
    on_files: Option<FilesCallback>,
    files_over: Option<FilesOver>,
    /// A row pressed, maybe being dragged.
    drag: Option<Drag>,
    /// The dragged rows' picture beside the pointer (an overlay).
    drag_picture: Option<crate::kit::WidgetId>,
    /// Rows can be selected together (D-251, opt-in): the other selected
    /// nodes besides `selected`'s, the node ⇧ extends from, and whether a
    /// plain press on a selected row clears the others on release (unless
    /// it drags them).
    multi: bool,
    extra: Vec<u32>,
    anchor: Option<u32>,
    clear_on_up: bool,
    /// How folders read when expanded are scanned (an excluded folder's
    /// contents, D-382).
    scan_rules: ScanRules,
    /// An icon per node, before `icon_for` (symbols by kind).
    node_icons: Vec<Option<oxide_render::Icon>>,
    /// A state per node, shown by its icon (D-1039): a spinner in its
    /// place while it works, the state's words as its tooltip and
    /// accessible description. Spinners turn from `spin_epoch`.
    node_states: Vec<Option<NodeState>>,
    /// A tile per node, in place of its icon (a project's initials).
    node_tiles: Vec<Option<NodeTile>>,
    /// Tiles' letters shaped at `label_scale`, by their text.
    tile_lines: HashMap<String, ShapedLine>,
    spin_epoch: std::time::Instant,
    /// The icon of mounted folders' top rows (S12: Scratches and
    /// Consoles).
    mount_icon: Option<oxide_render::Icon>,
    /// Icons by name (Language Profiles add theirs); folders and generic
    /// file types when it gives none.
    icon_for: Option<IconFor>,
    /// The root's path as shown after its name (`~/…`).
    root_path: String,
    /// Name colours by path relative to the root (`src/main.rs`), e.g. a
    /// file's VCS status.
    colors: HashMap<String, crate::theme::Paint>,
    /// Colours for a folder and everything in it (ignored folders), under
    /// `colors`.
    subtree_colors: HashMap<String, crate::theme::Paint>,
    /// Space at the top for a header laid over it (D-223): the rows start
    /// below it and scroll up under it; the search field sits below it.
    inset_top: f32,
    /// What a footer over the bottom covers (D-223): rows scrolled into
    /// view stay above it (the last ones can still reach the bottom).
    inset_bottom: f32,
    /// Space after the last row, scrolled to as rows are: room at the
    /// end, as `inset_top` gives at the start.
    trailing: f32,
    /// A blur at the foot while rows run on below it (D-223), fading out
    /// over the last of the scroll (D-226); drawn before the scrollbar, so
    /// the bar stays sharp over it (D-224).
    foot: Option<Foot>,
    /// The header over the inset is opaque (D-227): a hairline under it
    /// while the rows are scrolled, blits leave the inset alone, and rows
    /// aren't drawn in it.
    hairline: bool,
    /// Vertical lines down each level of the hierarchy (D-229).
    indent_guides: bool,
    /// Focused when last drawn (the selection's colour, for expansions).
    drawn_focused: bool,
    /// Rows clipped by the view's edge show in full on hover (D-230; opt
    /// in, D-240).
    expanding: bool,
    /// The root isn't a row: its children are the top level (D-232).
    hide_root: bool,
    /// Nodes drawn without an icon (the label where it would be; D-232).
    iconless: Vec<bool>,
    /// Nodes' labels in styles of their own (a count muted, code coloured;
    /// D-232), over the plain or root label.
    node_spans: Vec<Option<NodeSpans>>,
    /// A second, small icon after a node's icon (a symbol's visibility,
    /// D-233), by node id.
    node_marks: Vec<Option<oxide_render::Icon>>,
    /// Text in columns at each row's right end, muted (D-253): a build
    /// step's time and duration. Each column is as wide as its widest
    /// text (measured once, then cached), right-aligned; labels stop
    /// short of them.
    node_details: Vec<Option<Vec<String>>>,
    /// The detail columns' colours (muted where not given; D-264).
    detail_colors: Vec<Option<crate::theme::Paint>>,
    detail_widths: Vec<f32>,
    /// Details after the names (S22).
    details_inline: bool,
    /// Single cells' colours over their columns' (D-474).
    node_detail_colors: Vec<Option<Vec<Option<crate::theme::Paint>>>>,
    /// Checkable (D-436): a box before each row's icon, and the nodes
    /// checked.
    checks: Option<std::collections::HashSet<u32>>,
    /// Paths (from the root) with problems (D-731): their names get a
    /// red wave under them, as IntelliJ's problem files and their folders.
    problems: std::collections::HashSet<String>,
    /// Small icons after paths' names (a bookmarked file's, D-733).
    badges: HashMap<String, Vec<Badge>>,
    /// Rows' background tints by path (file colours by scope, D-736),
    /// asked for the rows drawn and cached by node.
    tint_for: Option<TintFor>,
    tints: HashMap<u32, Option<oxide_render::Color>>,
    /// A single click on a folder opens or closes it (IntelliJ's Open
    /// Directories with Single Click, D-730).
    single_click_dirs: bool,
    /// The folder pressed, opened or closed on release if not dragged.
    toggle_on_up: Option<u32>,
}

/// A row's background tint by its path from the root and whether it's a
/// folder (file colours, D-736).
pub type TintFor = std::rc::Rc<dyn Fn(&str, bool) -> Option<oxide_render::Color>>;

/// IntelliJ's waved underline (its problem files', D-731) from `x0` to
/// `x1` under baseline `y`, as the editor draws diagnostics.
fn wave(cx: &mut DrawCx, x0: f32, x1: f32, y: f32) {
    let mut x = x0;
    while x < x1 {
        // A triangle wave, period 4 px, amplitude 1.5 px.
        let phase = ((x - x0) % 4.0) / 4.0;
        let dy = if phase < 0.5 {
            phase * 2.0
        } else {
            2.0 - phase * 2.0
        } * 2.0
            - 1.0;
        cx.scene.quad(Quad::fill(
            Rect::new(x, y + dy * 1.5, 1.5, 1.2),
            theme::EDITOR_ERROR.get(),
        ));
        x += 1.0;
    }
}

/// Indent guides (D-229): faint, a little above the panel.
const INDENT_GUIDE: crate::theme::Token = theme::INDENT_GUIDE;

/// A tree's foot blur: its height and look.
#[derive(Clone, Copy, Debug)]
struct Foot {
    height: f32,
    radius: f32,
    tint: crate::theme::Paint,
    overlay: crate::theme::Paint,
}

/// A node's label's own styles (D-232).
pub type NodeSpans = Vec<(std::ops::Range<usize>, oxide_render::SpanStyle)>;

/// A detail's parts: a lead before a tab (an arrow) and the rest, or the
/// whole text (D-437).
fn detail_parts(text: &str) -> Vec<&str> {
    match text.split_once('\t') {
        Some((lead, rest)) => vec![lead, rest],
        None => vec![text],
    }
}

/// `path` for display: the home folder as `~`.
fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

/// Called with a file's absolute path when the user opens it.
pub type OpenCallback = Box<dyn FnMut(&mut EventCx, PathBuf)>;
/// A file to preview, and whether Space asked (else a single click).
pub type PreviewCallback = Box<dyn FnMut(&mut EventCx, PathBuf, bool)>;
/// Called with the node opened (a symbol tree, D-218).
pub type OpenNodeCallback = Box<dyn FnMut(&mut EventCx, u32)>;

/// Called on a right-click with the row's file (absolute) and where
/// (window px; D-244).
pub type MenuCallback = Box<dyn FnMut(&mut EventCx, PathBuf, (f32, f32))>;
type DeleteCallback = Box<dyn FnMut(&mut EventCx)>;
pub type NodeMenuCallback = Box<dyn FnMut(&mut EventCx, u32, (f32, f32))>;
pub type DropCallback = Box<dyn FnMut(&mut EventCx, Vec<PathBuf>, PathBuf)>;
/// Rows dragged out of the view and let go there (window px).
pub type FilesCallback = Box<dyn FnMut(&mut EventCx, Vec<PathBuf>, PathBuf)>;
pub type DropOutCallback = Box<dyn FnMut(&mut EventCx, Vec<PathBuf>, (f32, f32))>;

/// A row pressed (D-248): which node, where; dragging once the mouse has
/// moved [`DRAG_START`]; the folder it would go into.
struct Drag {
    node: u32,
    start: (f32, f32),
    active: bool,
    target: Option<u32>,
}

/// The rows a drag carries, drawn beside the pointer (D-1798062471): each
/// one's icon and name, past [`DRAG_ROWS`] how many more. The mouse goes
/// through it.
struct DragPicture {
    rows: Vec<(oxide_render::Icon, String)>,
    more: usize,
    style: TextStyle,
}

impl DragPicture {
    fn lines(&self, text: &mut oxide_render::TextSystem, s: f32) -> Vec<ShapedLine> {
        let mut lines: Vec<_> = self
            .rows
            .iter()
            .map(|(_, name)| text.shape_line(name, &[], theme::UI_TEXT.get(), &self.style, s))
            .collect();
        if self.more > 0 {
            let more = format!("{} more", self.more);
            let color = theme::UI_TEXT_SECONDARY.get();
            lines.push(text.shape_line(&more, &[], color, &self.style, s));
        }
        lines
    }
}

impl Widget for DragPicture {
    fn hit_testable(&self) -> bool {
        false
    }

    fn measure(&mut self, cx: &mut crate::kit::MeasureCx, _: Option<f32>) -> (f32, f32) {
        let lines = self.lines(cx.text, cx.scale);
        let w = lines.iter().map(|l| l.width).fold(0.0, f32::max) / cx.scale;
        (
            (DRAG_PAD + ICON + 6.0 + w.min(DRAG_NAME_MAX) + DRAG_PAD).ceil(),
            lines.len() as f32 * row_height(),
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let (b, s) = (cx.bounds(), cx.scale);
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(4.0)
                .border(1.0, theme::POPUP_BORDER.get()),
        );
        let x = b.x + DRAG_PAD;
        let lx = x + ICON + 6.0;
        let end = b.x + b.w - DRAG_PAD;
        for (i, line) in self.lines(cx.text, s).iter().enumerate() {
            let y = b.y + i as f32 * row_height();
            if let Some((icon, _)) = self.rows.get(i) {
                let iy = y + (row_height() - ICON) / 2.0;
                cx.text.paint_icon(cx.scene, icon, (x, iy), ICON, 1.0);
            }
            let at = (lx, y + (row_height() - line.height / s) / 2.0);
            if line.width / s > DRAG_NAME_MAX {
                cx.text
                    .paint_line_fading_out(cx.scene, line, at, end - DETAIL_FADE, end);
            } else {
                cx.text.paint_line(cx.scene, line, at);
            }
        }
    }

    fn accessibility(&mut self, cx: &mut crate::kit::AccessCx) {
        let names: Vec<_> = self.rows.iter().map(|(_, n)| n.as_str()).collect();
        cx.node.set_label(names.join(", "));
    }

    crate::impl_as_any!();
}

/// Where a drag's picture goes with the pointer at `pos`: clear of the
/// arrow, below the row it points at.
fn drag_picture_at(pos: (f32, f32)) -> Rect {
    Rect::new((pos.0 + 14.0).round(), (pos.1 + 12.0).round(), 1.0, 1.0)
}

/// Files dragged from another app over the view: the folder they'd go
/// into, the row under them and since when, and the last time they were
/// followed (for scrolling at a steady speed).
struct FilesOver {
    target: Option<u32>,
    row: Option<u32>,
    since: std::time::Instant,
    last: std::time::Instant,
}

/// What the view looked like, to work out what an event changed.
#[derive(Clone, PartialEq)]
struct ViewState {
    selected: usize,
    /// The other selected rows (D-251).
    extra_rows: Vec<usize>,
    scroll: f32,
    rows: usize,
    query: Option<String>,
    preedit: bool,
    /// The search field's caret and selection anchor: moving either
    /// repaints the field (D-067).
    search_caret: Option<(usize, Option<usize>)>,
    /// First row whose contents changed (expand/collapse), if any.
    changed_from: Option<usize>,
}

impl TreeView {
    pub fn new(tree: FileTree) -> Self {
        let mut expanded = vec![false; tree.nodes.len()];
        expanded[0] = true;
        let mut view = Self {
            rows: Vec::new(),
            tree,
            expanded,
            selected: 0,
            scroll: 0.0,
            bars: Scrollbars::new(true, true),
            scroll_x: 0.0,
            content_w: 0.0,
            momentum: Momentum { velocity: 0.0 },
            wheel_rest: Default::default(),
            labels: HashMap::new(),
            label_scale: 0.0,
            search: None,
            search_matched: true,
            blink_epoch: std::time::Instant::now(),
            search_drawn_focused: false,
            search_collapsed: false,
            search_opened: false,
            bounds: Rect::default(),
            style: TextStyle {
                family: theme::ui_font().into(),
                size: theme::UI_FONT_SIZE,
                line_height: 1.3,
                cell_grid: false,
                // Inter, as IntelliJ: regular weight (D-135).
                weight: 400.0,
                ligatures: true,
            },
            label: "Project".into(),
            on_open: None,
            pending_open: None,
            on_preview: None,
            pending_preview: None,
            on_open_node: None,
            owner_loads: false,
            on_open_member: None,
            loads: Vec::new(),
            double_click_opens: false,
            on_menu: None,
            on_menu_node: None,
            on_delete: None,
            on_select: None,
            on_drop: None,
            on_drop_out: None,
            on_files: None,
            files_over: None,
            drag: None,
            drag_picture: None,
            multi: false,
            extra: Vec::new(),
            anchor: None,
            clear_on_up: false,
            node_icons: Vec::new(),
            node_states: Vec::new(),
            node_tiles: Vec::new(),
            tile_lines: HashMap::new(),
            spin_epoch: std::time::Instant::now(),
            mount_icon: None,
            icon_for: None,
            scan_rules: ScanRules::default(),
            root_path: String::new(),
            colors: HashMap::new(),
            subtree_colors: HashMap::new(),
            inset_top: 0.0,
            inset_bottom: 0.0,
            trailing: 0.0,
            foot: None,
            hairline: false,
            indent_guides: false,
            drawn_focused: false,
            expanding: false,
            hide_root: false,
            iconless: Vec::new(),
            node_spans: Vec::new(),
            node_marks: Vec::new(),
            node_details: Vec::new(),
            detail_colors: Vec::new(),
            detail_widths: Vec::new(),
            details_inline: false,
            node_detail_colors: Vec::new(),
            checks: None,
            problems: Default::default(),
            badges: HashMap::new(),
            tint_for: None,
            tints: HashMap::new(),
            single_click_dirs: false,
            toggle_on_up: None,
        };
        view.root_path = shown_path(&view.tree.root);
        view.reset_rows();
        view
    }

    /// A box before each row's icon (D-436), as IntelliJ's Select Paths
    /// tree: a click on it, or Space, checks or unchecks the row.
    pub fn checkable(mut self) -> Self {
        self.checks = Some(Default::default());
        self
    }

    /// The checked rows' paths (absolute), in the tree's order.
    pub fn checked_paths(&self) -> Vec<PathBuf> {
        let Some(checks) = &self.checks else {
            return Vec::new();
        };
        let mut ids: Vec<u32> = checks.iter().copied().collect();
        ids.sort_unstable();
        ids.into_iter()
            .map(|id| self.tree.root.join(self.tree.path(id)))
            .collect()
    }

    /// Check or uncheck node `id` (a checkable tree's).
    pub fn set_checked(&mut self, id: u32, on: bool) {
        if let Some(checks) = &mut self.checks {
            if on {
                checks.insert(id);
            } else {
                checks.remove(&id);
            }
        }
    }

    pub fn is_checked(&self, id: u32) -> bool {
        self.checks.as_ref().is_some_and(|c| c.contains(&id))
    }

    /// Where a row's icon goes from its indent: after the box in a
    /// checkable tree.
    fn icon_x(&self) -> f32 {
        if self.checks.is_some() {
            ICON_X + CHECK_W
        } else {
            ICON_X
        }
    }

    /// Unloaded nodes are the owner's to fill (D-596): expanding one
    /// shows it open and empty, and reports it in `take_loads`; the owner
    /// then gives the tree with its children (`set_tree`).
    pub fn owner_loads(mut self) -> Self {
        self.owner_loads = true;
        self
    }

    /// Speed search finds rows inside closed folders too, and opens the
    /// folders above the match it selects (D-1797036983), as IntelliJ's Project
    /// view does. Folders not read yet (an excluded one's) aren't searched.
    pub fn search_collapsed(mut self) -> Self {
        self.search_collapsed = true;
        self
    }

    /// The unloaded nodes expanded since last asked (`owner_loads`).
    pub fn take_loads(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.loads)
    }

    /// Show rows clipped by the view's right edge in full while the mouse
    /// is over them (D-230, D-240): the Project tree's and the Find
    /// window's do; the Structure tool window's doesn't.
    pub fn expanding(mut self) -> Self {
        self.expanding = true;
        self
    }

    /// Icons for rows: `f` gets a name and whether it's a folder; `None`
    /// falls back to the generic icons.
    pub fn icons(mut self, f: impl Fn(&str, bool) -> Option<oxide_render::Icon> + 'static) -> Self {
        self.icon_for = Some(Box::new(f));
        self
    }

    /// The rules the tree was scanned with, for folders read later.
    pub fn set_scan_rules(&mut self, rules: ScanRules) {
        self.scan_rules = rules;
    }

    /// The icon of mounted folders' top rows (S12).
    pub fn set_mount_icon(&mut self, icon: Option<oxide_render::Icon>) {
        self.mount_icon = icon;
    }

    fn icon(&self, id: u32, node: &Node) -> oxide_render::Icon {
        if let Some(Some(i)) = self.node_icons.get(id as usize) {
            return i.clone();
        }
        if let Some(i) = &self.mount_icon
            && node.depth == 0
            && id != 0
        {
            return i.clone();
        }
        // A member's (S22).
        if let Some(m) = &node.member {
            return m
                .icon
                .clone()
                .unwrap_or_else(|| crate::icons::for_file("").clone());
        }
        // A folder's kind (D-382).
        if let Some(k) = node.kind {
            return k.icon().clone();
        }
        if let Some(i) = self
            .icon_for
            .as_ref()
            .and_then(|f| f(&node.name, node.is_dir))
        {
            return i;
        }
        if node.is_dir {
            crate::icons::folder().clone()
        } else {
            crate::icons::for_file(&node.name).clone()
        }
    }

    /// Colour names by their path relative to the root (`src/main.rs`).
    /// Returns whether anything changed (repaint the view then).
    pub fn set_colors(&mut self, colors: HashMap<String, crate::theme::Paint>) -> bool {
        if colors == self.colors {
            return false;
        }
        self.colors = colors;
        self.labels.clear();
        true
    }

    /// Colour paths and everything under them (`target`: the folder and
    /// all it holds), where `set_colors` gives no colour of its own.
    /// Whether anything changed (repaint the view then).
    pub fn set_subtree_colors(&mut self, colors: HashMap<String, crate::theme::Paint>) -> bool {
        if colors == self.subtree_colors {
            return false;
        }
        self.subtree_colors = colors;
        self.labels.clear();
        true
    }

    /// A path's colour: its own, else its nearest folder's subtree colour.
    fn color_of(
        colors: &HashMap<String, crate::theme::Paint>,
        subtree_colors: &HashMap<String, crate::theme::Paint>,
        path: &str,
    ) -> Option<crate::theme::Paint> {
        if let Some(c) = colors.get(path) {
            return Some(*c);
        }
        if subtree_colors.is_empty() {
            return None;
        }
        let mut p = path;
        loop {
            if let Some(c) = subtree_colors.get(p) {
                return Some(*c);
            }
            p = &p[..p.rfind('/')?];
        }
    }

    /// Mark paths (from the root, `src/main.rs`) as having problems
    /// (D-731): a red wave under their names. Whether anything changed
    /// (repaint the view then).
    pub fn set_problems(&mut self, problems: std::collections::HashSet<String>) -> bool {
        if problems == self.problems {
            return false;
        }
        self.problems = problems;
        true
    }

    /// Whether the path (from the root) is marked as having problems.
    pub fn has_problem(&self, rel: &str) -> bool {
        self.problems.contains(rel)
    }

    /// Small icons after paths' names (D-733), in order. Whether anything
    /// changed.
    pub fn set_badges(&mut self, badges: HashMap<String, Vec<Badge>>) -> bool {
        if badges == self.badges {
            return false;
        }
        self.badges = badges;
        true
    }

    /// What a row's badges say, if anything.
    fn badge_text(&self, id: u32) -> Option<String> {
        let badges = badges_of(&self.badges, &self.tree, id).iter();
        let badges = badges.filter(|b| !b.text.is_empty());
        let texts: Vec<&str> = badges.map(|b| b.text.as_str()).collect();
        (!texts.is_empty()).then(|| texts.join(", "))
    }

    /// Rows' background tints (file colours, D-736): `f` is asked for
    /// the rows drawn, by path from the root; `None` takes them away.
    /// Repaint the view after.
    pub fn set_tints(&mut self, f: Option<TintFor>) {
        self.tint_for = f;
        self.tints.clear();
    }

    /// A single click on a folder opens or closes it (D-730).
    pub fn set_single_click_dirs(&mut self, on: bool) {
        self.single_click_dirs = on;
    }

    /// Open files with Enter or a double-click: `f` gets the absolute path.
    pub fn on_open(mut self, f: impl FnMut(&mut EventCx, PathBuf) + 'static) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }

    /// A file row clicked once, or Space on one (unless speed search is
    /// open): `f` gets its path and whether it was Space (D-587), to show
    /// it in a preview tab.
    /// A member opened (S22: Show Members): its file and line (0-based).
    pub fn on_open_member(mut self, f: impl FnMut(&mut EventCx, PathBuf, u32) + 'static) -> Self {
        self.on_open_member = Some(Box::new(f));
        self
    }

    pub fn on_preview(mut self, f: impl FnMut(&mut EventCx, PathBuf, bool) + 'static) -> Self {
        self.on_preview = Some(Box::new(f));
        self
    }

    /// A right-click on a row selects it and calls `f` with its file and
    /// where (D-244): its context menu.
    pub fn on_menu(mut self, f: impl FnMut(&mut EventCx, PathBuf, (f32, f32)) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }

    /// A right-click, as [`on_menu`](Self::on_menu), with the row's node
    /// (D-896): for trees whose nodes aren't files.
    pub fn on_menu_node(mut self, f: impl FnMut(&mut EventCx, u32, (f32, f32)) + 'static) -> Self {
        self.on_menu_node = Some(Box::new(f));
        self
    }

    /// Called when ⌫ or ⌦ is pressed (in speed search they edit its text):
    /// for owners whose rows can be deleted ([`Self::selected_rows`]).
    pub fn on_delete(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_delete = Some(Box::new(f));
        self
    }

    /// Called with the node selected when input (a click, keys, assistive
    /// technology) selects another (D-433); not for selections made
    /// through code (`select`, `set_tree`).
    pub fn on_select(mut self, f: impl FnMut(&mut EventCx, u32) + 'static) -> Self {
        self.on_select = Some(Box::new(f));
        self
    }

    /// Tell `on_select` if input moved the selection off `before`.
    fn notify_select(&mut self, cx: &mut EventCx, before: u32) {
        let now = self.selected_node();
        if now != before
            && let Some(f) = &mut self.on_select
        {
            f(cx, now);
        }
    }

    /// Rows can be dragged onto folders (D-248): `f` gets the rows' files
    /// (all the selected ones when a selected row is dragged, D-251) and
    /// the folder they were dropped in (a file's own folder when dropped on
    /// a file). Not the root, not into itself or where it already is.
    pub fn on_drop(mut self, f: impl FnMut(&mut EventCx, Vec<PathBuf>, PathBuf) + 'static) -> Self {
        self.on_drop = Some(Box::new(f));
        self
    }

    /// Rows dragged out of the view (with `on_drop` set) and let go
    /// elsewhere in the window: `f` gets their files and where (window
    /// px), e.g. a terminal typing their paths (S12).
    pub fn on_drop_out(
        mut self,
        f: impl FnMut(&mut EventCx, Vec<PathBuf>, (f32, f32)) + 'static,
    ) -> Self {
        self.on_drop_out = Some(Box::new(f));
        self
    }

    /// Files can be dropped in from other apps (D-1797977211): `f` gets
    /// them and the folder they were let go on (a file's own folder on a
    /// file, the root below the rows). Ones dragged out of here and back go
    /// to [`on_drop`](Self::on_drop), as if they'd never left.
    pub fn on_files(
        mut self,
        f: impl FnMut(&mut EventCx, Vec<PathBuf>, PathBuf) + 'static,
    ) -> Self {
        self.on_files = Some(Box::new(f));
        self
    }

    /// The folder `files` let go at `pos` would go into, if they can: not
    /// into one of them, nor where all of them already are.
    fn files_target(&self, pos: (f32, f32), files: &[PathBuf]) -> Option<u32> {
        let mut dir = match self.row_at(pos.0, pos.1) {
            Some(row) => self.rows[row],
            None => {
                let r = self.rows_rect();
                let end = r.y + self.lead() + self.rows.len() as f32 * row_height() - self.scroll;
                let inside = pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 < r.y + r.h;
                if !inside || pos.1 < end {
                    return None;
                }
                0
            }
        };
        while dir != 0 && !self.tree.nodes[dir as usize].is_dir {
            dir = self.tree.nodes[dir as usize].parent;
        }
        let to = self.tree.root.join(self.tree.path(dir));
        let bad = files.iter().any(|f| to.starts_with(f))
            || files.iter().all(|f| f.parent() == Some(to.as_path()));
        (!bad).then_some(dir)
    }

    /// Files are held at `pos`: the rows scroll near the top and bottom, a
    /// closed folder rested on opens, and the folder they'd go into shows.
    /// The row opened, if one was.
    fn files_held(
        &mut self,
        cx: &mut EventCx,
        pos: (f32, f32),
        files: &[PathBuf],
    ) -> Option<usize> {
        use crate::theme::motion;
        let now = std::time::Instant::now();
        let mut over = self.files_over.take().unwrap_or(FilesOver {
            target: None,
            row: None,
            since: now,
            last: now,
        });
        let dt = (now - over.last).as_secs_f32().min(0.05);
        over.last = now;
        let r = self.rows_rect();
        let (top, bottom) = (r.y + self.lead(), r.y + r.h - self.inset_bottom);
        let was = self.scroll;
        // Whole device pixels are kept back until there's one to move by.
        let step = (motion::DRAG_SCROLL_SPEED * dt).max(1.0);
        if pos.1 < top + row_height() {
            self.scroll_by(-step);
        } else if pos.1 >= bottom - row_height() {
            self.scroll_by(step);
        }
        let row = self.row_at(pos.0, pos.1);
        let node = row.map(|r| self.rows[r]);
        if node != over.row {
            over.row = node;
            over.since = now;
        }
        let mut opened = None;
        if let (Some(row), Some(node)) = (row, node)
            && self.tree.nodes[node as usize].is_dir
            && !self.is_expanded(row)
        {
            if now - over.since >= motion::DRAG_OPEN_DELAY {
                self.set_expanded(row, true);
                opened = Some(row);
            } else {
                cx.set_needs_display_in_at(
                    self.row_rect(row),
                    over.since + motion::DRAG_OPEN_DELAY,
                );
            }
        }
        let target = self.files_target(pos, files);
        if target != over.target {
            if self.scroll != was {
                // Rows move under the change: the whole view.
                cx.set_needs_display();
            } else {
                self.repaint_node(cx, over.target);
                self.repaint_node(cx, target);
            }
            over.target = target;
        }
        self.files_over = Some(over);
        opened
    }

    /// Rows can be selected together (D-251): ⌘-click adds or removes one,
    /// ⇧-click and ⇧↑/⇧↓ select a range.
    pub fn multi_select(mut self) -> Self {
        self.multi = true;
        self
    }

    /// Whether `node` is selected (the main selection or another).
    fn is_selected_node(&self, node: u32) -> bool {
        self.rows.get(self.selected) == Some(&node) || self.extra.contains(&node)
    }

    /// Every selected row's node in row order, those inside another
    /// selected one too: for owners whose rows aren't files in folders.
    pub fn selected_rows(&self) -> Vec<u32> {
        self.rows
            .iter()
            .copied()
            .filter(|&n| self.is_selected_node(n))
            .collect()
    }

    /// The selection, for an owner to carry over to a new tree whose nodes
    /// it knows by more than their names ([`Self::set_row_selection`]).
    pub fn row_selection(&self) -> RowSelection {
        let main = self.selected_node();
        RowSelection {
            main,
            others: self
                .selected_rows()
                .into_iter()
                .filter(|&n| n != main)
                .collect(),
            anchor: self.anchor,
        }
    }

    /// Select these rows, without scrolling to them; ones not shown are
    /// left out. Repaint the view afterwards.
    pub fn set_row_selection(&mut self, s: RowSelection) {
        let Some(row) = self.rows.iter().position(|&n| n == s.main) else {
            return;
        };
        self.selected = row;
        self.extra = s.others;
        self.extra.retain(|n| *n != s.main && self.rows.contains(n));
        self.anchor = s.anchor.filter(|n| self.rows.contains(n));
    }

    /// The selected nodes in row order (the main one among them), leaving
    /// out any inside another selected folder.
    pub fn selected_nodes(&self) -> Vec<u32> {
        let nodes: Vec<u32> = self
            .rows
            .iter()
            .copied()
            .filter(|&n| self.is_selected_node(n))
            .collect();
        let inside = |n: u32| {
            let mut p = n;
            while p != 0 {
                p = self.tree.nodes[p as usize].parent;
                if nodes.contains(&p) && p != n {
                    return true;
                }
            }
            false
        };
        nodes.iter().copied().filter(|&n| !inside(n)).collect()
    }

    /// The selected rows' files (see [`Self::selected_nodes`]).
    /// The selected files and folders; a member (S22) isn't one, so a
    /// file's operations (Delete, Rename) never reach its file through it.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_nodes()
            .into_iter()
            .filter(|&n| self.tree.nodes[n as usize].member.is_none())
            .map(|n| self.tree.root.join(self.tree.path(n)))
            .collect()
    }

    /// Whether `action` is its owner's Delete ([`Self::on_delete`]).
    fn deletes(&self, action: &Action) -> bool {
        use crate::kit::actions::{DELETE_BACKWARD, DELETE_FORWARD};
        self.on_delete.is_some()
            && self.search.is_none()
            && (*action == DELETE_BACKWARD || *action == DELETE_FORWARD)
    }

    /// Back to one selected row.
    fn clear_extra(&mut self) {
        self.extra.clear();
        self.anchor = None;
    }

    /// Select from the anchor to `row` (⇧-click, ⇧↑/⇧↓).
    fn select_range_to(&mut self, row: usize) {
        let anchor_node = *self.anchor.get_or_insert(self.rows[self.selected]);
        let from = self
            .rows
            .iter()
            .position(|&n| n == anchor_node)
            .unwrap_or(self.selected);
        let (a, b) = (from.min(row), from.max(row));
        self.select(row);
        let main = self.rows[self.selected];
        self.extra = self.rows[a..=b]
            .iter()
            .copied()
            .filter(|&n| n != main)
            .collect();
    }

    /// The nodes a drag from `from` carries: the selection if `from` is
    /// in it (D-251), else just it.
    fn dragged(&self, from: u32) -> Vec<u32> {
        if self.extra.is_empty() || !self.is_selected_node(from) {
            vec![from]
        } else {
            self.selected_nodes()
        }
    }

    /// The picture of a drag from `from`: the rows it carries, in the
    /// tree's order.
    fn picture_of(&self, from: u32) -> DragPicture {
        let mut nodes = self.dragged(from);
        nodes.sort_by_key(|n| self.rows.iter().position(|r| r == n));
        DragPicture {
            more: nodes.len().saturating_sub(DRAG_ROWS),
            rows: nodes
                .iter()
                .take(DRAG_ROWS)
                .map(|&n| {
                    let node = &self.tree.nodes[n as usize];
                    (self.icon(n, node), node.name.to_string())
                })
                .collect(),
            style: self.style.clone(),
        }
    }

    /// The folder rows dragged from `from` would go into at `pos`, if they
    /// can go there (D-248): not into any of them, and not where all of
    /// them already are.
    fn drop_target_at(&self, pos: (f32, f32), from: u32) -> Option<u32> {
        let row = self.row_at(pos.0, pos.1)?;
        let mut dir = self.rows[row];
        // A file's folder: past a nested file's holder and a member's file
        // (S22).
        while dir != 0 && !self.tree.nodes[dir as usize].is_dir {
            dir = self.tree.nodes[dir as usize].parent;
        }
        let moving = self.dragged(from);
        if moving
            .iter()
            .all(|&m| dir == self.tree.nodes[m as usize].parent)
        {
            return None;
        }
        // Not into one of them or anything inside it.
        let mut n = dir;
        loop {
            if moving.contains(&n) {
                return None;
            }
            if n == 0 {
                return Some(dir);
            }
            n = self.tree.nodes[n as usize].parent;
        }
    }

    /// Repaint the row showing `node`, if it's in view.
    fn repaint_node(&self, cx: &mut EventCx, node: Option<u32>) {
        if let Some(row) = node.and_then(|n| self.rows.iter().position(|&r| r == n)) {
            cx.set_needs_display_in(self.row_rect(row));
        }
    }

    /// Open nodes by id (any node, with children or not), not by path.
    pub fn on_open_node(mut self, f: impl FnMut(&mut EventCx, u32) + 'static) -> Self {
        self.on_open_node = Some(Box::new(f));
        self
    }

    /// A double-click opens nodes with children too (to `on_open_node`),
    /// rather than expanding them; their arrow still does.
    pub fn double_click_opens(mut self) -> Self {
        self.double_click_opens = true;
        self
    }

    /// An icon for each node (by id), over the name-based ones.
    pub fn set_node_icons(&mut self, icons: Vec<Option<oxide_render::Icon>>) {
        self.node_icons = icons;
        self.labels.clear();
    }

    /// A state for each node (by id), shown by its icon (D-1039): a
    /// spinner in the icon's place while `spinning`, and `text` as the
    /// icon's tooltip and the row's accessible description. Says whether
    /// they changed (repaint if so).
    pub fn set_node_states(&mut self, states: Vec<Option<NodeState>>) -> bool {
        if states == self.node_states {
            return false;
        }
        self.node_states = states;
        true
    }

    /// A tile for each node (by id), drawn in place of its icon: a
    /// project's initials on its colour, as the title bar shows it. Says
    /// whether they changed (repaint if so).
    pub fn set_node_tiles(&mut self, tiles: Vec<Option<NodeTile>>) -> bool {
        if tiles == self.node_tiles {
            return false;
        }
        self.node_tiles = tiles;
        true
    }

    fn node_state(&self, id: u32) -> Option<&NodeState> {
        self.node_states.get(id as usize).and_then(Option::as_ref)
    }

    /// What follows the root's name (its path by default).
    pub fn set_root_detail(&mut self, detail: String) {
        self.root_path = detail;
        self.labels.remove(&0);
    }

    /// Select node `node`, expanding its ancestors, and scroll it into
    /// view. Repaint the view afterwards.
    pub fn select_node(&mut self, node: u32) {
        if node as usize >= self.tree.nodes.len() {
            return;
        }
        let mut p = self.tree.nodes[node as usize].parent;
        let mut changed = false;
        while p != node && (p as usize) < self.expanded.len() {
            if !self.expanded[p as usize] {
                self.expanded[p as usize] = true;
                changed = true;
            }
            if p == 0 {
                break;
            }
            p = self.tree.nodes[p as usize].parent;
        }
        if changed {
            self.reset_rows();
        }
        if let Some(row) = self.rows.iter().position(|&r| r == node) {
            self.select(row);
        }
    }

    /// Space on a file previews it (D-587), unless searching or the tree
    /// checks rows. True if it did.
    fn space_preview(&mut self, cx: &mut EventCx) -> bool {
        if self.on_preview.is_none() || self.checks.is_some() || self.search.is_some() {
            return false;
        }
        let node = self.rows[self.selected];
        if self.tree.nodes[node as usize].is_dir {
            return false;
        }
        self.pending_preview = Some((node, true));
        self.flush_open(cx);
        true
    }

    /// Hand a pending open (or preview) to the callback.
    fn flush_open(&mut self, cx: &mut EventCx) {
        if let Some((node, by_key)) = self.pending_preview.take() {
            let path = self.tree.root.join(self.tree.path(node));
            if let Some(f) = &mut self.on_preview {
                f(cx, path, by_key);
            }
        }
        if let Some(node) = self.pending_open
            && let Some(f) = &mut self.on_open_node
        {
            self.pending_open = None;
            f(cx, node);
            return;
        }
        if let Some(node) = self.pending_open.take() {
            let path = self.tree.root.join(self.tree.path(node));
            // A member (S22): its line, if the owner takes it.
            if let Some(m) = &self.tree.nodes[node as usize].member
                && let Some(f) = &mut self.on_open_member
            {
                f(cx, path, m.line);
                return;
            }
            if let Some(f) = &mut self.on_open {
                f(cx, path);
            }
        }
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn node_at(&self, row: usize) -> u32 {
        self.rows[row]
    }

    pub fn selected_node(&self) -> u32 {
        self.rows.get(self.selected).copied().unwrap_or(0)
    }

    /// The rows from the top: the root (unless hidden) and what's open.
    fn reset_rows(&mut self) {
        self.rows = self.visible_descendants(0);
        if !self.hide_root {
            self.rows.insert(0, 0);
        }
        // Mounted folders after the root, at its level (S12).
        let tops: Vec<u32> = self.tree.mount_tops().collect();
        for m in tops {
            self.rows.push(m);
            if self.expanded.get(m as usize).copied().unwrap_or(false) {
                let below = self.visible_descendants(m);
                self.rows.extend(below);
            }
        }
    }

    /// Don't show the root as a row (D-232): its children are the top
    /// level, at no indent.
    pub fn set_hide_root(&mut self, hide: bool) {
        self.hide_root = hide;
        self.reset_rows();
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        self.labels.clear();
    }

    /// Which nodes have no icon (by id; D-232): their labels start where
    /// the icon would.
    pub fn set_iconless(&mut self, iconless: Vec<bool>) {
        self.iconless = iconless;
        self.labels.clear();
    }

    /// Labels in styles of their own, by node id (D-232): spans over each
    /// node's name.
    pub fn set_node_spans(&mut self, spans: Vec<Option<NodeSpans>>) {
        self.node_spans = spans;
        self.labels.clear();
    }

    /// A mark after each node's icon (by id; D-233), as IntelliJ shows a
    /// symbol's visibility beside its kind.
    pub fn set_node_marks(&mut self, marks: Vec<Option<oxide_render::Icon>>) {
        self.node_marks = marks;
        self.labels.clear();
    }

    /// Columns of muted text at the rows' right ends, by node (D-253).
    pub fn set_node_details(&mut self, details: Vec<Option<Vec<String>>>) {
        self.node_details = details;
        self.detail_widths.clear();
    }

    /// Each detail column's colour (`None`: muted), e.g. a change's added
    /// lines in green and removed in red (D-264).
    pub fn set_detail_colors(&mut self, colors: Vec<Option<crate::theme::Paint>>) {
        self.detail_colors = colors;
    }

    /// Colours for single cells, by node then column (`None`: the
    /// column's): a session's state in a list, coloured when it needs you
    /// (D-474).
    pub fn set_node_detail_colors(
        &mut self,
        colors: Vec<Option<Vec<Option<crate::theme::Paint>>>>,
    ) {
        self.node_detail_colors = colors;
    }

    /// The rows' detail columns, by node.
    pub fn node_details(&self) -> &[Option<Vec<String>>] {
        &self.node_details
    }

    /// Details drawn after each name, joined by commas, rather than in
    /// columns at the right (S22: the Project view's File Details, as
    /// IntelliJ's).
    pub fn set_details_inline(&mut self, inline: bool) {
        self.details_inline = inline;
    }

    /// Where the detail columns start (window px), if there are any.
    fn details_left(&self, bounds: Rect) -> Option<f32> {
        if self.detail_widths.is_empty() || self.details_inline {
            return None;
        }
        let total: f32 =
            self.detail_widths.iter().sum::<f32>() + DETAIL_GAP * self.detail_widths.len() as f32;
        Some(bounds.x + bounds.w - DETAIL_RIGHT - total + DETAIL_GAP)
    }

    fn mark(&self, id: u32) -> Option<&oxide_render::Icon> {
        self.node_marks.get(id as usize)?.as_ref()
    }

    /// A node's indent level as drawn: one less with the root hidden.
    fn level(&self, node: &Node) -> f32 {
        node.depth.saturating_sub(u16::from(self.hide_root)) as f32
    }

    /// A node's label's left edge from its row's indent.
    fn label_x(&self, id: u32) -> f32 {
        let extra = self.icon_x() - ICON_X;
        extra
            + if self.iconless.get(id as usize).copied().unwrap_or(false) {
                ICON_X
            } else if self.mark(id).is_some() {
                LABEL_X + MARK_W
            } else {
                LABEL_X
            }
    }

    fn visible_descendants(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = self.tree.nodes[id as usize]
            .children
            .iter()
            .rev()
            .copied()
            .collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            if self.expanded[n as usize] {
                stack.extend(self.tree.nodes[n as usize].children.iter().rev());
            }
        }
        out
    }

    /// Node `n`'s name, if there's such a node.
    pub fn node_name(&self, n: u32) -> Option<&str> {
        self.tree.nodes.get(n as usize).map(|node| &*node.name)
    }

    pub fn is_expanded(&self, row: usize) -> bool {
        self.expanded[self.rows[row] as usize]
    }

    pub fn set_expanded(&mut self, row: usize, expand: bool) {
        let id = self.rows[row];
        let node = &self.tree.nodes[id as usize];
        if !node.expands() || self.expanded[id as usize] == expand {
            return;
        }
        if expand {
            if self.owner_loads {
                if node.unloaded && !self.loads.contains(&id) {
                    self.loads.push(id);
                }
            // An excluded folder's contents, read now (D-382).
            } else if self.tree.load(id, &self.scan_rules) {
                self.expanded.resize(self.tree.nodes.len(), false);
                self.labels.clear();
            }
            self.expanded[id as usize] = true;
            let rows = self.visible_descendants(id);
            // The selected row stays selected, further down.
            if self.selected > row {
                self.selected += rows.len();
            }
            self.rows.splice(row + 1..row + 1, rows);
        } else {
            let depth = node.depth;
            let end = self.rows[row + 1..]
                .iter()
                .position(|&r| self.tree.nodes[r as usize].depth <= depth)
                .map_or(self.rows.len(), |p| row + 1 + p);
            self.rows.drain(row + 1..end);
            self.expanded[id as usize] = false;
            if self.selected > row && self.selected < end {
                self.selected = row;
            } else if self.selected >= end {
                self.selected -= end - row - 1;
            }
        }
    }

    /// Open node `n` and the nodes above it (for an owner that opens some
    /// rows by itself, as Agent Sessions does a project), keeping the
    /// selected node. Nothing happens for a node that can't open, or one
    /// still to be read. Repaint the view afterwards.
    pub fn expand_node(&mut self, n: u32) {
        if n as usize >= self.tree.nodes.len() {
            return;
        }
        let selected = self.selected_node();
        let mut id = n;
        loop {
            let node = &self.tree.nodes[id as usize];
            if node.expands() && !node.unloaded {
                self.expanded[id as usize] = true;
            }
            if id == 0 {
                break;
            }
            id = node.parent;
        }
        self.reset_rows();
        self.selected = self.rows.iter().position(|&r| r == selected).unwrap_or(0);
    }

    /// Replace the tree (the folder changed on disk), keeping which
    /// folders are expanded, the selected path (else the row index) and
    /// the scroll. Repaint the whole view afterwards.
    pub fn set_tree(&mut self, tree: FileTree) {
        self.tints.clear();
        // Its nodes are the old tree's; the next frame says again.
        self.files_over = None;
        // The owner's nodes keep their ids (D-596): by id, as names repeat.
        if self.owner_loads {
            let selected = self.selected_node();
            self.clear_extra();
            self.content_w = 0.0;
            let was = std::mem::take(&mut self.expanded);
            self.expanded = (0..tree.nodes.len())
                .map(|i| {
                    i == 0 || (tree.nodes[i].expands() && was.get(i).copied().unwrap_or(false))
                })
                .collect();
            self.tree = tree;
            self.labels.clear();
            self.reset_rows();
            self.selected = self.rows.iter().position(|&r| r == selected).unwrap_or(0);
            self.scroll = self.snap(self.scroll.clamp(0.0, self.max_scroll()));
            return;
        }
        let old = &self.tree;
        let expanded: std::collections::HashSet<String> = (1..old.nodes.len())
            .filter(|&i| self.expanded[i] && old.nodes[i].member.is_none())
            .map(|i| old.path(i as u32))
            .collect();
        let selected = old.path(self.selected_node());
        self.clear_extra();
        // Widths again from the new rows (the caller repaints the view).
        self.content_w = 0.0;
        let mut tree = tree;
        // Excluded folders that were open: read again (D-382), and any
        // open inside them.
        let mut i = 0;
        while i < tree.nodes.len() {
            if tree.nodes[i].unloaded && expanded.contains(&tree.path(i as u32)) {
                tree.load(i as u32, &self.scan_rules);
            }
            i += 1;
        }
        self.expanded = (0..tree.nodes.len())
            .map(|i| {
                let n = &tree.nodes[i];
                // Members aren't kept open: their paths are their file's.
                i == 0
                    || (n.expands()
                        && n.member.is_none()
                        && expanded.contains(&tree.path(i as u32)))
            })
            .collect();
        self.tree = tree;
        self.labels.clear();
        self.reset_rows();
        let row = self
            .rows
            .iter()
            .position(|&r| self.tree.path(r) == selected)
            .unwrap_or(self.selected);
        self.selected = row.min(self.rows.len().saturating_sub(1));
        self.scroll = self.snap(self.scroll.clamp(0.0, self.max_scroll()));
        if self.search.is_some() {
            self.search_matched = self.find_match_node(true, true).is_some();
        }
    }

    pub fn expand_all(&mut self) {
        let selected = self.selected_node();
        // Not into unread (excluded) folders: they stay closed (D-382).
        for (i, n) in self.tree.nodes.iter().enumerate() {
            self.expanded[i] = n.expands() && !n.unloaded;
        }
        self.reset_rows();
        self.selected = self.rows.iter().position(|&r| r == selected).unwrap_or(0);
    }

    pub fn collapse_all(&mut self) {
        self.expanded.iter_mut().for_each(|e| *e = false);
        self.expanded[0] = true;
        self.reset_rows();
        self.selected = 0;
        self.scroll = 0.0;
    }

    /// Leave `px` at the top for a header laid over the view (D-223): the
    /// rows start below it and scroll up under it.
    pub fn set_inset_top(&mut self, px: f32) {
        self.inset_top = px;
    }

    /// Leave `px` after the last row, inside the scroll: the end's room,
    /// as `set_inset_top` gives the start's.
    pub fn set_trailing_space(&mut self, px: f32) {
        self.trailing = px;
    }

    /// Keep rows scrolled into view `px` above the bottom (a footer over
    /// it while there's more below, D-223).
    pub fn set_inset_bottom(&mut self, px: f32) {
        self.inset_bottom = px;
    }

    /// Blur the bottom `height` px while rows run on below it (D-223): a
    /// progressive backdrop blur, strongest at the bottom edge, at full
    /// strength while at least `height` px are left to scroll and fading
    /// with what's left (D-226), gone at the end; the scrollbar stays
    /// sharp over it (D-224). Rows scrolled into view stay above it.
    pub fn set_foot(
        &mut self,
        height: f32,
        radius: f32,
        tint: crate::theme::Paint,
        overlay: crate::theme::Paint,
    ) {
        self.inset_bottom = height;
        self.foot = Some(Foot {
            height,
            radius,
            tint,
            overlay,
        });
    }

    /// No foot blur (D-227).
    pub fn clear_foot(&mut self) {
        self.foot = None;
        self.inset_bottom = 0.0;
    }

    /// Draw indent guides (D-229): a vertical line under each expanded
    /// node's chevron, down through its children. Returns whether it
    /// changed (the caller repaints).
    pub fn set_indent_guides(&mut self, on: bool) -> bool {
        let changed = self.indent_guides != on;
        self.indent_guides = on;
        changed
    }

    /// An opaque header over the inset instead of a blurred one (D-227):
    /// a hairline (`theme::SHELL`, as the editor's gutter's) under it
    /// while the rows are scrolled down, and scrolls leave the inset and
    /// the hairline's row alone. Rows aren't drawn in the inset, so
    /// nothing need cover it.
    pub fn set_top_hairline(&mut self, on: bool) {
        self.hairline = on;
    }

    /// The hairline's row under an opaque header, while it shows.
    fn hairline_rect(&self) -> Option<Rect> {
        let lead = self.lead();
        (self.hairline && lead > 0.0 && self.scroll > 0.0).then(|| {
            let r = self.rows_rect();
            Rect::new(r.x, r.y + lead, r.w, 1.0)
        })
    }

    /// The foot's strength now (0 to 1; 0 without one): the scroll left
    /// over its height (D-226).
    pub fn foot_strength(&self) -> f32 {
        self.foot_strength_at(self.scroll)
    }

    fn foot_strength_at(&self, scroll: f32) -> f32 {
        self.foot.map_or(0.0, |f| {
            ((self.max_scroll() - scroll) / f.height.max(1.0)).clamp(0.0, 1.0)
        })
    }

    fn foot_rect(&self, frame: Rect) -> Option<Rect> {
        let f = self.foot?;
        let h = f.height.min(frame.h);
        Some(Rect::new(frame.x, frame.y + frame.h - h, frame.w, h))
    }

    /// Whether rows run on below the view's bottom edge (more to scroll
    /// to), e.g. for a blur there (D-223).
    pub fn more_below(&self) -> bool {
        self.scroll < self.max_scroll() - 0.5
    }

    /// The search field (under the inset), whether or not it shows.
    fn search_field_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y + self.inset_top, b.w, SEARCH_HEIGHT)
    }

    /// Above the rows: the search field (under the inset) while it shows.
    fn search_height(&self) -> f32 {
        if self.search.is_some() {
            self.inset_top + SEARCH_HEIGHT
        } else {
            0.0
        }
    }

    /// Before the first row in the rows' area: the inset, unless the
    /// search field already sits below it.
    fn lead(&self) -> f32 {
        if self.search.is_some() {
            0.0
        } else {
            self.inset_top
        }
    }

    /// The first row drawn.
    fn first_row(&self) -> usize {
        ((self.scroll - self.lead()).max(0.0) / row_height()) as usize
    }

    fn viewport_height(&self) -> f32 {
        (self.bounds.h - self.search_height()).max(0.0)
    }

    /// How far rows can scroll sideways (D-227).
    fn max_scroll_x(&self) -> f32 {
        (self.content_w - self.rows_rect().w).max(0.0)
    }

    /// Scroll sideways by `dx`: the rows repaint (no blit), and the
    /// horizontal bar shows for a while.
    fn scroll_x_by(&mut self, cx: &mut EventCx, dx: f32) {
        let x = self.snap((self.scroll_x + dx).clamp(0.0, self.max_scroll_x()));
        self.set_scroll_x(cx, x);
    }

    fn set_scroll_x(&mut self, cx: &mut EventCx, x: f32) {
        if x != self.scroll_x {
            self.scroll_x = x;
            self.bars.wake_h();
            cx.set_needs_display_in(self.rows_rect());
        }
    }

    /// The horizontal bar's row, while it shows: kept out of blits (it's
    /// fixed while rows move under it).
    fn h_bar_row(&self) -> Option<Rect> {
        self.bars.h_track(&self.geometry())
    }

    fn max_scroll(&self) -> f32 {
        (self.lead() + self.rows.len() as f32 * row_height() + self.trailing
            - self.viewport_height())
        .max(0.0)
    }

    /// Scroll position snapped to whole device pixels (so blits match a
    /// fresh render), given the last known scale.
    fn snap(&self, v: f32) -> f32 {
        let s = if self.label_scale > 0.0 {
            self.label_scale
        } else {
            1.0
        };
        (v * s).round() / s
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = self.snap((self.scroll + dy).clamp(0.0, self.max_scroll()));
    }

    /// Select a row and scroll it into view.
    pub fn select(&mut self, row: usize) {
        self.selected = row.min(self.rows.len().saturating_sub(1));
        // Clear of the inset at the top (a header over it).
        let top = self.selected as f32 * row_height();
        let vh = self.viewport_height();
        // Not laid out yet: nothing to scroll into (D-232).
        if vh <= 0.0 {
            return;
        }
        if top < self.scroll {
            self.scroll = top;
        } else if self.lead() + top + row_height() > self.scroll + vh - self.inset_bottom {
            self.scroll = self.lead() + top + row_height() - vh + self.inset_bottom;
        }
        self.scroll = self.snap(self.scroll.clamp(0.0, self.max_scroll()));
    }

    /// Row index of the next row (from `from`, in `dir`, wrapping) whose name
    /// matches the current search query.
    fn find_match(&self, from: usize, forward: bool, include_from: bool) -> Option<usize> {
        let query = Query::new(&self.search.as_ref()?.text);
        self.next_in(&self.rows, &query, from, forward, include_from)
    }

    /// The index in `order` of the next node (from index `from`, in
    /// `forward`'s direction, wrapping) whose name matches `query`.
    fn next_in(
        &self,
        order: &[u32],
        query: &Query,
        from: usize,
        forward: bool,
        include_from: bool,
    ) -> Option<usize> {
        let n = order.len();
        if n == 0 {
            return None;
        }
        let start = if include_from { 0 } else { 1 };
        (start..=n).find_map(|i| {
            let at = if forward {
                (from + i) % n
            } else {
                (from + n - i % n) % n
            };
            query
                .matches(&self.tree.nodes[order[at] as usize].name)
                .then_some(at)
        })
    }

    /// Every node the search can reach (D-1797036983), in the order the rows
    /// would show them with every folder open: the root unless hidden,
    /// what's under it, then the mounted folders and what's under them.
    fn search_order(&self) -> Vec<u32> {
        let nodes = &self.tree.nodes;
        let walk = |top: u32, out: &mut Vec<u32>| {
            let mut stack: Vec<u32> = nodes[top as usize].children.iter().rev().copied().collect();
            while let Some(n) = stack.pop() {
                out.push(n);
                stack.extend(nodes[n as usize].children.iter().rev());
            }
        };
        let mut out = Vec::with_capacity(nodes.len());
        if !self.hide_root {
            out.push(0);
        }
        walk(0, &mut out);
        for m in self.tree.mount_tops() {
            out.push(m);
            walk(m, &mut out);
        }
        out
    }

    /// The node of the next match from the selection (in `forward`'s
    /// direction, wrapping): among the rows shown, or among every node
    /// with `search_collapsed` (D-1797036983).
    fn find_match_node(&self, forward: bool, include_from: bool) -> Option<u32> {
        if !self.search_collapsed {
            return self
                .find_match(self.selected, forward, include_from)
                .map(|row| self.rows[row]);
        }
        let query = Query::new(&self.search.as_ref()?.text);
        let order = self.search_order();
        let selected = self.selected_node();
        let from = order.iter().position(|&id| id == selected).unwrap_or(0);
        self.next_in(&order, &query, from, forward, include_from)
            .map(|at| order[at])
    }

    /// Select the search's match `node`, opening the folders above it if
    /// it's in a closed one (D-1797036983).
    fn select_match(&mut self, node: u32) {
        // It alone: rows selected before may be far out of sight.
        self.clear_extra();
        if let Some(row) = self.rows.iter().position(|&r| r == node) {
            self.select(row);
        } else {
            self.select_node(node);
            self.search_opened = true;
        }
    }

    pub fn search_query(&self) -> Option<&str> {
        self.search.as_ref().map(|s| s.text.as_str())
    }

    /// Call after changing the search text: selects the first match at or
    /// after the current selection.
    pub fn search_edited(&mut self) {
        let found = self.find_match_node(true, true);
        self.search_matched = found.is_some();
        if let Some(node) = found {
            self.select_match(node);
        }
    }

    /// Select the next (or previous) row matching the search, wrapping.
    pub fn next_match(&mut self, forward: bool) {
        if let Some(node) = self.find_match_node(forward, false) {
            self.select_match(node);
        }
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let top = self.bounds.y + self.search_height();
        if x < self.bounds.x || x >= self.bounds.x + self.bounds.w || y < top {
            return None;
        }
        let at = y - top + self.scroll - self.lead();
        if at < 0.0 {
            return None;
        }
        let row = (at / row_height()) as usize;
        (row < self.rows.len()).then_some(row)
    }

    /// The rows area (below the search field).
    fn rows_rect(&self) -> Rect {
        let b = self.bounds;
        let top = b.y + self.search_height();
        Rect::new(b.x, top, b.w, (b.y + b.h - top).max(0.0))
    }

    fn geometry(&self) -> Geometry {
        // The bar stays below the inset (a header over it).
        let r = self.rows_rect();
        let lead = self.lead().min(r.h);
        Geometry {
            view: Rect::new(r.x, r.y + lead, r.w, r.h - lead),
            content: (
                self.content_w.max(r.w),
                self.rows.len() as f32 * row_height(),
            ),
            offset: (self.scroll_x, self.scroll),
        }
    }

    /// The scrollbar's column. It's always kept out of blits (the thumb
    /// is fixed while rows move) and repainted when the rows scroll or
    /// change in number (D-187).
    fn bar_column(&self) -> Rect {
        let r = self.rows_rect();
        Rect::new(r.x + (r.w - BAR).max(0.0), r.y, BAR.min(r.w), r.h)
    }

    /// Repaint `r` (rows), split at the scrollbar's column: whole, a row
    /// would merge with the column's full-height repaint into everything.
    fn damage(&self, cx: &mut EventCx, r: Rect) {
        let col = self.bar_column();
        let left = Rect::new(r.x, r.y, (col.x - r.x).clamp(0.0, r.w), r.h);
        cx.set_needs_display_in(left);
        cx.set_needs_display_in(r.intersect(&col));
    }

    /// Scroll the rows' pixels, not the scrollbar's.
    fn scroll_rows(&self, cx: &mut EventCx, dy: f32) {
        // The vertical bar shows while the rows move (D-240); the column
        // repaints below.
        self.bars.wake_v();
        let r = self.rows_rect();
        let mut blit = Rect::new(r.x, r.y, (r.w - BAR).max(0.0), r.h);
        // Under an opaque header (D-227): only below it and its hairline,
        // which repaints (it comes and goes with the scroll).
        if self.hairline && self.lead() > 0.0 {
            let top = self.lead() + 1.0;
            blit = Rect::new(blit.x, blit.y + top, blit.w, (blit.h - top).max(0.0));
            // Split at the bar's column, so it doesn't merge with it.
            let y = r.y + self.lead();
            let col = (r.w - BAR).max(0.0);
            cx.set_needs_display_in(Rect::new(r.x, y, col, 1.0));
            cx.set_needs_display_in(Rect::new(r.x + col, y, r.w - col, 1.0));
        }
        // Not the horizontal bar's row: it repaints instead (D-227).
        if let Some(row) = self.h_bar_row() {
            blit.h = (row.y - blit.y).clamp(0.0, blit.h);
            cx.set_needs_display_in(Rect::new(r.x, row.y, r.w, row.h));
        }
        cx.scroll_rect(blit, 0.0, dy);
        // The foot's blurred pixels the blit carries (D-225): the tree
        // can't see this widget's own backdrop while it's handling an
        // event or an update (it's borrowed out), so repaint them here.
        // Shown before the scroll or after it (its strength follows the
        // scroll, D-226).
        let foot_showed =
            self.foot_strength_at(self.scroll + dy) > 0.0 || self.foot_strength() > 0.0;
        if let Some(foot) = self.foot_rect(self.bounds)
            && foot_showed
        {
            let carried = Rect::new(foot.x, foot.y + dy, foot.w, foot.h).intersect(&blit);
            for d in [foot, carried] {
                if d.w > 0.0 && d.h > 0.0 {
                    cx.set_needs_display_in(d);
                }
            }
        }
        // Between the insets (D-223): a header or footer over them blurs
        // what's under it, so the blit repaints those strips whole anyway,
        // with the band it carries their blurred pixels into (`dy` past
        // them); a column touching them would merge everything into one.
        // The foot repaints across the full width (the column too), merged
        // with what touches it: the band the blit carries it into while
        // that overlaps it (`|dy|` up to its height), or else the strip the
        // move exposes beside it. The header's own strip joins without
        // merging (`widen_damage_for_backdrops`), so the column repaints
        // from the header down.
        let col = self.bar_column();
        let lead = self.lead();
        let mut bottom = 0.0;
        if foot_showed {
            let inset = self.inset_bottom;
            bottom = inset;
            if dy < 0.0 {
                bottom = if -dy <= inset { inset - dy } else { -dy };
            }
        }
        // The horizontal bar's row repaints whole (D-227).
        if let Some(row) = self.h_bar_row() {
            bottom = bottom.max(col.y + col.h - row.y);
        }
        cx.set_needs_display_in(Rect::new(
            col.x,
            col.y + lead,
            col.w,
            (col.h - lead - bottom).max(0.0),
        ));
    }

    /// Where `node`'s row is drawn (window coordinates), if it's shown:
    /// for a click aimed at it (tests, verifiers).
    pub fn node_rect(&self, node: u32) -> Option<Rect> {
        let row = self.rows.iter().position(|&r| r == node)?;
        Some(self.row_rect(row))
    }

    fn row_rect(&self, row: usize) -> Rect {
        let r = self.rows_rect();
        Rect::new(
            r.x,
            r.y + self.lead() + row as f32 * row_height() - self.scroll,
            r.w,
            row_height(),
        )
        .intersect(&r)
    }

    fn rows_from(&self, row: usize) -> Rect {
        let r = self.rows_rect();
        let y = (r.y + self.lead() + row as f32 * row_height() - self.scroll).max(r.y);
        Rect::new(r.x, y, r.w, (r.y + r.h - y).max(0.0))
    }

    fn state(&self, changed_from: Option<usize>) -> ViewState {
        ViewState {
            selected: self.selected,
            extra_rows: self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, n)| self.extra.contains(n))
                .map(|(r, _)| r)
                .collect(),
            scroll: self.scroll,
            rows: self.rows.len(),
            query: self.search.as_ref().map(|s| s.text.clone()),
            preedit: self.search.as_ref().is_some_and(|s| s.preedit.is_some()),
            search_caret: self.search.as_ref().map(|s| (s.caret, s.anchor)),
            changed_from,
        }
    }

    /// Invalidate what changed between `before` and now (D-051).
    fn invalidate_changes(
        &mut self,
        cx: &mut EventCx,
        before: &ViewState,
        changed_from: Option<usize>,
    ) {
        let after = self.state(changed_from);
        if after.query != before.query
            || after.preedit != before.preedit
            || after.search_caret != before.search_caret
        {
            // Typing or moving the caret shows it solid again.
            self.blink_epoch = std::time::Instant::now();
        }
        if std::mem::take(&mut self.search_opened) {
            // The search opened folders (D-1797036983): the rows below moved.
            cx.set_needs_display();
            return;
        }
        if after.query.is_some() != before.query.is_some() {
            // The search field appeared or went: everything shifted.
            cx.set_needs_display();
            return;
        }
        if after.query != before.query || after.preedit != before.preedit {
            // The field and every visible row's highlights.
            cx.set_needs_display();
            return;
        }
        if after.search_caret != before.search_caret {
            // The caret moved or the selection changed: just the field.
            cx.set_needs_display_in(self.search_field_rect());
        }
        if let Some(row) = changed_from {
            self.damage(cx, self.rows_from(row));
        }
        if after.scroll != before.scroll {
            self.scroll_rows(cx, before.scroll - after.scroll);
        } else if after.rows != before.rows {
            cx.set_needs_display_in(self.bar_column());
        }
        if after.selected != before.selected || changed_from.is_some() {
            // The old highlight is where the old row now sits (rows below a
            // toggle moved; those are repainted above anyway).
            self.damage(cx, self.row_rect(before.selected));
            self.damage(cx, self.row_rect(after.selected));
        }
        // Rows joining or leaving the selection (D-251).
        if after.extra_rows != before.extra_rows {
            for &r in before
                .extra_rows
                .iter()
                .filter(|r| !after.extra_rows.contains(r))
                .chain(
                    after
                        .extra_rows
                        .iter()
                        .filter(|r| !before.extra_rows.contains(r)),
                )
            {
                self.damage(cx, self.row_rect(r));
            }
        }
    }

    /// Commands (ADR 0002). With speed search open, Up/Down jump between
    /// matches and the editing/caret actions go to the search field.
    /// Returns (handled, first row whose contents changed).
    fn command(&mut self, action: &Action) -> (bool, Option<usize>) {
        use crate::kit::actions::*;
        let last = self.rows.len().saturating_sub(1);
        let page = (self.viewport_height() / row_height()).floor().max(1.0) as usize;
        let a = action;
        if let Some(search) = &mut self.search {
            if *a == CANCEL {
                self.search = None;
                return (true, None);
            }
            if *a == MOVE_DOWN || *a == MOVE_UP {
                self.next_match(*a == MOVE_DOWN);
                return (true, None);
            }
            match search.perform(a) {
                InputResult::Ignored => {}
                result => {
                    let empty = search.text.is_empty();
                    if result == InputResult::Edited {
                        self.search_edited();
                    }
                    if empty {
                        self.search = None;
                    }
                    return (true, None);
                }
            }
        }
        let mut changed_from = None;
        if self.multi && (*a == MOVE_DOWN_SEL || *a == MOVE_UP_SEL) {
            let row = if *a == MOVE_DOWN_SEL {
                (self.selected + 1).min(last)
            } else {
                self.selected.saturating_sub(1)
            };
            self.select_range_to(row);
            return (true, None);
        }
        if *a != EXPAND_ALL && *a != COLLAPSE_ALL && *a != INSERT_NEWLINE {
            self.clear_extra();
        }
        if *a == MOVE_DOWN {
            self.select((self.selected + 1).min(last));
        } else if *a == MOVE_UP {
            self.select(self.selected.saturating_sub(1));
        } else if *a == MOVE_RIGHT {
            let row = self.selected;
            if self.tree.nodes[self.rows[row] as usize].expands() {
                if self.is_expanded(row) {
                    self.select((row + 1).min(last));
                } else {
                    self.set_expanded(row, true);
                    changed_from = Some(row);
                }
            }
        } else if *a == MOVE_LEFT {
            let row = self.selected;
            let id = self.rows[row];
            if self.tree.nodes[id as usize].expands() && self.is_expanded(row) {
                self.set_expanded(row, false);
                changed_from = Some(row);
            } else if id != 0 {
                let parent = self.tree.nodes[id as usize].parent;
                if let Some(p) = self.rows[..row].iter().rposition(|&r| r == parent) {
                    self.select(p);
                }
            }
        } else if *a == PAGE_DOWN {
            self.select((self.selected + page).min(last));
        } else if *a == PAGE_UP {
            self.select(self.selected.saturating_sub(page));
        } else if *a == MOVE_TO_BEGINNING_OF_LINE || *a == MOVE_TO_BEGINNING_OF_DOCUMENT {
            self.select(0);
        } else if *a == MOVE_TO_END_OF_LINE || *a == MOVE_TO_END_OF_DOCUMENT {
            self.select(last);
        } else if *a == INSERT_NEWLINE {
            let row = self.selected;
            let node = self.rows.get(row).copied().unwrap_or(0);
            if self.tree.nodes[node as usize].is_dir && self.on_open_node.is_none() {
                let expanded = self.is_expanded(row);
                self.set_expanded(row, !expanded);
                changed_from = Some(row);
            } else {
                self.pending_open = Some(node);
            }
        } else if *a == EXPAND_ALL {
            self.expand_all();
            let sel = self.selected;
            self.select(sel);
            changed_from = Some(0);
        } else if *a == COLLAPSE_ALL {
            self.collapse_all();
            changed_from = Some(0);
        } else {
            return (false, None);
        }
        (true, changed_from)
    }

    /// Raw keys: printable text opens/feeds speed search (like IntelliJ).
    fn key(&mut self, cx: &mut EventCx, key: &winit::event::KeyEvent) -> bool {
        let printable = key
            .text
            .as_deref()
            .is_some_and(|t| t.chars().all(|c| !c.is_control()) && !t.is_empty());
        let m = cx.modifiers();
        if !printable || m.super_key() || m.control_key() {
            return false;
        }
        if key.text.as_deref() == Some(" ") && self.space_preview(cx) {
            return true;
        }
        // Space checks a checkable tree's row (D-436), unless searching.
        if self.checks.is_some() && self.search.is_none() && key.text.as_deref() == Some(" ") {
            let node = self.rows[self.selected];
            let on = !self.is_checked(node);
            self.set_checked(node, on);
            cx.set_needs_display_in(self.row_rect(self.selected));
            return true;
        }
        let event = WindowEvent::KeyboardInput {
            device_id: winit::event::DeviceId::dummy(),
            event: key.clone(),
            is_synthetic: false,
        };
        self.search_input(&event)
    }

    /// Feed a key/IME event to the speed-search field.
    fn search_input(&mut self, event: &WindowEvent) -> bool {
        let search = self.search.get_or_insert_with(TextInput::default);
        let result = search.handle(event);
        let empty = search.text.is_empty() && search.preedit.is_none();
        if result == InputResult::Edited {
            self.search_edited();
        }
        if empty {
            self.search = None;
        }
        result != InputResult::Ignored
    }
}

impl Widget for TreeView {
    /// The selected row (D-1141): the tree keeps it in its own view; laid
    /// out whole in a scroll view, that view follows it.
    fn selection_rect(&self) -> Option<Rect> {
        if self.rows.is_empty() || self.bounds.w <= 0.0 {
            return None;
        }
        let r = self.rows_rect();
        Some(Rect::new(
            0.0,
            r.y - self.bounds.y + self.lead() + self.selected as f32 * row_height() - self.scroll,
            r.w,
            row_height(),
        ))
    }

    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.labels.clear();
        self.tile_lines.clear();
        // Tints are resolved colours: asked again in the new theme.
        self.tints.clear();
        // The UI font may have changed with it (D-591).
        self.style.family = theme::ui_font().into();
    }

    fn style(&self) -> taffy::Style {
        taffy::Style {
            flex_grow: 1.0,
            size: taffy::Size {
                width: taffy::Dimension::percent(1.0),
                height: taffy::Dimension::auto(),
            },
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(0.0),
                height: taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let bounds = cx.bounds();
        // Not the first draw (from no size at all).
        let resized = self.bounds.w > 0.0 && self.bounds.w != bounds.w;
        self.bounds = bounds;
        // Sideways (D-227): kept in range; a resize that leaves rows wider
        // than the view shows the bar a while.
        self.scroll_x = self.snap(self.scroll_x.clamp(0.0, self.max_scroll_x()));
        if resized && self.max_scroll_x() > 0.0 {
            self.bars.wake_h();
        }
        if self.label_scale != cx.scale {
            self.labels.clear();
            self.tile_lines.clear();
            self.label_scale = cx.scale;
        }
        self.scroll = self.snap(self.scroll.clamp(0.0, self.max_scroll()));
        let s = cx.scale;
        let focused = cx.is_focused() && cx.is_window_focused();
        self.drawn_focused = focused;
        cx.scene.quad(Quad::fill(bounds, theme::PANEL.get()));
        // Detail columns' widths (D-253), once per set of details.
        if self.detail_widths.is_empty() && self.node_details.iter().any(Option::is_some) {
            let mut widths: Vec<f32> = Vec::new();
            // Each text measured once: tens of thousands of rows repeat a
            // few hundred counts ("+3", "−1").
            let mut seen: std::collections::HashSet<(usize, &str)> =
                std::collections::HashSet::new();
            for cols in self.node_details.iter().flatten() {
                for (k, text) in cols.iter().enumerate() {
                    if !seen.insert((k, text.as_str())) {
                        continue;
                    }
                    let w = detail_parts(text)
                        .iter()
                        .map(|t| {
                            cx.text
                                .shape_line(t, &[], theme::TEXT_MUTED.get(), &self.style, s)
                                .width
                                / s
                        })
                        .sum::<f32>()
                        + if text.contains('\t') {
                            DETAIL_LEAD_GAP
                        } else {
                            0.0
                        };
                    if widths.len() <= k {
                        widths.resize(k + 1, 0.0);
                    }
                    widths[k] = widths[k].max(w);
                }
            }
            self.detail_widths = widths;
        }
        let details_left = self.details_left(bounds);

        let field = self.search_field_rect();
        if let Some(search) = &mut self.search {
            // "Search for: <query>", red-tinted when nothing matches.
            let matched = search.text.is_empty() || self.search_matched;
            let fy = field.y;
            cx.scene.quad(Quad::fill(
                field,
                if matched {
                    theme::POPUP.get()
                } else {
                    theme::SEARCH_NO_MATCH.get()
                },
            ));
            cx.scene.quad(Quad::fill(
                Rect::new(bounds.x, fy + SEARCH_HEIGHT - 1.0, bounds.w, 1.0),
                theme::FOCUS_RING.get(),
            ));
            let label =
                cx.text
                    .shape_line("Search for:", &[], theme::TEXT_MUTED.get(), &self.style, s);
            let ty = fy + (SEARCH_HEIGHT - label.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &label, (bounds.x + 8.0, ty));
            // The caret blinks while the tree has the focus (D-1797036962).
            let mut show_caret = false;
            if focused && !self.search_drawn_focused {
                // Back from another window or app: the caret shows solid.
                self.blink_epoch = std::time::Instant::now();
            }
            self.search_drawn_focused = focused;
            if focused {
                let blink = theme::motion::CARET_BLINK;
                let phase = self.blink_epoch.elapsed().as_millis() / blink.as_millis();
                show_caret = phase.is_multiple_of(2);
                cx.set_needs_display_in_at(field, self.blink_epoch + blink * (phase as u32 + 1));
            }
            search.paint_with_caret(
                cx.scene,
                cx.text,
                s,
                (bounds.x + 16.0 + label.width / s, ty),
                &self.style,
                theme::TEXT.get(),
                show_caret,
            );
        }

        let rows_rect = self.rows_rect();
        // With a hairline, nothing over the inset may be opaque (the
        // Agent Sessions list's own 3 px): rows stop at it, as blits leave
        // the inset alone and would leave rows' slivers behind there.
        let lead = self.lead();
        if self.hairline && lead > 0.0 {
            cx.scene.push_clip(Rect::new(
                rows_rect.x,
                rows_rect.y + lead,
                rows_rect.w,
                (rows_rect.h - lead).max(0.0),
            ));
        } else {
            cx.scene.push_clip(rows_rect);
        }
        let top = rows_rect.y + lead;
        let first = self.first_row();
        let count = (rows_rect.h / row_height()) as usize + 2;
        let query = self.search.as_ref().map(|s| s.text.clone());
        // Rows' state dots (D-1039): where, the ring's colour and theirs.
        let mut dots: Vec<((f32, f32), oxide_render::Color, oxide_render::Color)> = Vec::new();
        // Rows' tiles: where, and which (by node). Over the rows' own
        // drawing (their selection), on the dots' layer.
        let mut tiles: Vec<(Rect, u32)> = Vec::new();
        for row in first..(first + count).min(self.rows.len()) {
            let id = self.rows[row];
            let node = &self.tree.nodes[id as usize];
            let y = top + row as f32 * row_height() - self.scroll;
            // Indent guides (D-229): one per ancestor, through the row,
            // under the chevron that opened it; under the selection.
            if self.indent_guides {
                let skip = u16::from(self.hide_root);
                for level in skip..node.depth {
                    let gx = bounds.x + LEFT + (level - skip) as f32 * INDENT + ICON / 2.0
                        - self.scroll_x;
                    let gx = (gx * s).round() / s;
                    cx.scene.quad(Quad::fill(
                        Rect::new(gx, y, 1.0, row_height()),
                        INDENT_GUIDE.get(),
                    ));
                }
            }
            let indent = LEFT + self.level(node) * INDENT;
            let x = bounds.x + indent - self.scroll_x;
            let label_x = self.label_x(id);
            let iy = y + (row_height() - ICON) / 2.0;
            if node.unloaded || !node.children.is_empty() {
                let chevron = if self.expanded[id as usize] {
                    crate::icons::chevron_down()
                } else {
                    crate::icons::chevron_right()
                };
                cx.text.paint_icon(cx.scene, chevron, (x, iy), ICON, 1.0);
            }
            let icon_x = self.icon_x();
            let checked = self.is_checked(id);
            if label_x != icon_x {
                if self.node_state(id).is_some_and(|s| s.spinning) {
                    // Working (D-1039): the spinner in the icon's place,
                    // repainting only its own rect.
                    let pad = (ICON - SPINNER) / 2.0;
                    crate::kit::widgets::draw_spinner(
                        cx,
                        Rect::new(x + icon_x + pad, iy + pad, SPINNER, SPINNER),
                        self.spin_epoch,
                    );
                } else {
                    if self
                        .node_tiles
                        .get(id as usize)
                        .is_some_and(Option::is_some)
                    {
                        tiles.push((Rect::new(x + icon_x, iy, ICON, ICON), id));
                    } else {
                        let icon = self.icon(id, node);
                        cx.text
                            .paint_icon(cx.scene, &icon, (x + icon_x, iy), ICON, 1.0);
                    }
                    if let Some(dot) = self.node_state(id).and_then(|s| s.dot.as_ref()) {
                        // Ringed in the row's background, to stand off the
                        // icon under it; over the icon, so drawn after the
                        // rows on a layer of their own.
                        let under = if row == self.selected || self.extra.contains(&id) {
                            if focused {
                                SELECTION_FOCUSED
                            } else {
                                SELECTION_UNFOCUSED
                            }
                        } else {
                            theme::PANEL
                        };
                        dots.push((
                            (x + icon_x + ICON - DOT + 1.0, iy - 1.0),
                            under.get(),
                            dot.get(),
                        ));
                    }
                }
                // Its mark, just after it (a symbol's visibility, D-233).
                if let Some(mark) = self.mark(id) {
                    cx.text
                        .paint_icon(cx.scene, mark, (x + icon_x + ICON - 1.0, iy), ICON, 1.0);
                }
            }
            let style = &self.style;
            let root_path = &self.root_path;
            let own = self.node_spans.get(id as usize).and_then(|s| s.as_ref());
            let line = self.labels.entry(id).or_insert_with(|| {
                if let Some(spans) = own {
                    cx.text
                        .shape_line_styled(&node.name, spans, theme::UI_TEXT.get(), style, s)
                } else if id == 0 {
                    // The project: its name in bold, then where it is.
                    let text = format!("{}  {root_path}", node.name);
                    let n = node.name.len();
                    let spans = [
                        (
                            0..n,
                            oxide_render::SpanStyle {
                                color: theme::UI_TEXT.get(),
                                bold: true,
                                ..Default::default()
                            },
                        ),
                        (
                            n..text.len(),
                            oxide_render::SpanStyle {
                                color: theme::UI_TEXT_SECONDARY.get(),
                                ..Default::default()
                            },
                        ),
                    ];
                    cx.text
                        .shape_line_styled(&text, &spans, theme::UI_TEXT.get(), style, s)
                } else {
                    let color = if self.colors.is_empty() && self.subtree_colors.is_empty() {
                        theme::UI_TEXT.get()
                    } else {
                        Self::color_of(&self.colors, &self.subtree_colors, &self.tree.path(id))
                            .map_or(theme::UI_TEXT.get(), |p| p.get())
                    };
                    cx.text.shape_line(&node.name, &[], color, style, s)
                }
            });
            let lx = x + label_x;
            let ly = y + (row_height() - line.height / s) / 2.0;
            // Its file colour (D-736), IntelliJ's: the row's background,
            // under the selection.
            if let Some(f) = &self.tint_for {
                let tint = *self
                    .tints
                    .entry(id)
                    .or_insert_with(|| f(&self.tree.path(id), node.is_dir));
                if let Some(c) = tint {
                    cx.scene.quad(Quad::fill(
                        Rect::new(bounds.x, y, bounds.w, row_height()),
                        c,
                    ));
                }
            }
            // The selection: as wide as the view, or the whole row when it's
            // wider (scrolled sideways with it; D-239). Under the icons and
            // text, which a layer draws after its quads.
            if row == self.selected || self.extra.contains(&id) {
                let color = if focused {
                    SELECTION_FOCUSED
                } else {
                    SELECTION_UNFOCUSED
                };
                let left = bounds.x + 4.0 - self.scroll_x;
                let right = (lx + line.width / s + 8.0).max(bounds.x + bounds.w - 4.0);
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(left, y + 1.0, right - left, row_height() - 2.0),
                        color.get(),
                    )
                    .rounded(4.0),
                );
            }
            // The folder a dragged row would go into (D-248).
            if self.drag.as_ref().is_some_and(|d| d.target == Some(id))
                || self
                    .files_over
                    .as_ref()
                    .is_some_and(|d| d.target == Some(id))
            {
                let left = bounds.x + 4.0 - self.scroll_x;
                let right = (lx + line.width / s + 8.0).max(bounds.x + bounds.w - 4.0);
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(left, y + 1.0, right - left, row_height() - 2.0),
                        DROP_FILL.get(),
                    )
                    .rounded(4.0)
                    .border(1.0, DROP_EDGE.get()),
                );
            }
            if self.checks.is_some() {
                // The box (D-436), over the selection: checked, or its fill and a hairline.
                let bs = crate::kit::widgets::CHECK_BOX;
                let r = Rect::new(x + ICON_X, y + (row_height() - bs) / 2.0, bs, bs);
                crate::kit::widgets::draw_check_box(cx, r, checked);
                if !checked {
                    cx.scene.quad(
                        Quad::fill(r, oxide_render::Color::TRANSPARENT)
                            .rounded(3.0)
                            .border(1.0, theme::CHECKBOX_BORDER.get()),
                    );
                }
            }
            if let Some(ranges) = query.as_deref().and_then(|q| match_ranges(&node.name, q)) {
                for r in ranges {
                    let x0 = lx + line.x_for_byte(r.start) / s;
                    let x1 = lx + line.x_for_byte(r.end) / s;
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(x0, y + 3.0, x1 - x0, row_height() - 6.0),
                            theme::SEARCH_MATCH.get(),
                        )
                        .rounded(3.0),
                    );
                }
            }
            // Labels stop short of the details (D-253), on rows that have
            // some (D-337: a long name without one runs on), at the row's
            // own first column with text: a row whose first columns are
            // empty (a session's time beside files' counts) keeps their
            // room (D-1092).
            let row_left = details_left
                .and_then(|dl| row_details_left(&self.node_details, &self.detail_widths, id, dl));
            match row_left {
                Some(dl) => {
                    let end = dl - 8.0;
                    cx.scene.push_clip(Rect::new(
                        bounds.x,
                        y,
                        (end - bounds.x).max(0.0),
                        row_height(),
                    ));
                    // Cut off by the details: it fades out into them.
                    if lx + line.width / s > end {
                        let from = (end - DETAIL_FADE).max(bounds.x);
                        cx.text
                            .paint_line_fading_out(cx.scene, line, (lx, ly), from, end);
                    } else {
                        cx.text.paint_line(cx.scene, line, (lx, ly));
                    }
                    cx.scene.pop_clip();
                }
                None => cx.text.paint_line(cx.scene, line, (lx, ly)),
            }
            // Problems (D-731): IntelliJ's red wave under the name.
            if !self.problems.is_empty() && id != 0 && self.problems.contains(&self.tree.path(id)) {
                let y0 = ((ly + line.baseline / s + 2.0) * s).round() / s;
                wave(cx, lx, lx + line.width / s, y0);
            }
            // Badges after the name (a bookmark, D-733; a lock).
            let mut badge_w = 0.0;
            for badge in badges_of(&self.badges, &self.tree, id) {
                let x = lx + line.width / s + badge_w + 4.0;
                cx.text
                    .paint_icon(cx.scene, &badge.icon, (x, iy), ICON, 1.0);
                badge_w += ICON + 4.0;
            }
            // Inline details (S22): after the name, muted.
            let mut inline_w = 0.0;
            if self.details_inline
                && let Some(Some(cols)) = self.node_details.get(id as usize)
            {
                let text = cols
                    .iter()
                    .filter(|c| !c.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                if !text.is_empty() {
                    let shaped =
                        cx.text
                            .shape_line(&text, &[], theme::TEXT_MUTED.get(), &self.style, s);
                    let tx = ((lx + line.width / s + badge_w + 8.0) * s).round() / s;
                    let ty = y + (row_height() - shaped.height / s) / 2.0;
                    cx.text.paint_line(cx.scene, &shaped, (tx, ty));
                    inline_w = shaped.width / s + 8.0;
                }
            }
            let mut right = indent + label_x + line.width / s + badge_w + inline_w + 8.0;
            // A label clipped short of the details: wide enough to scroll
            // it out from under them, the details still showing (D-368).
            if let Some(dl) = row_left {
                right += (bounds.x + bounds.w - (dl - 8.0)).max(0.0);
            }
            self.content_w = self.content_w.max(right);
            if let (Some(dl), Some(Some(cols))) = (details_left, self.node_details.get(id as usize))
            {
                let mut col_x = dl;
                for (k, text) in cols.iter().enumerate() {
                    let w = self.detail_widths.get(k).copied().unwrap_or(0.0);
                    let own = self
                        .node_detail_colors
                        .get(id as usize)
                        .and_then(|c| c.as_ref()?.get(k).copied().flatten());
                    let color = own
                        .or_else(|| self.detail_colors.get(k).copied().flatten())
                        .map_or(theme::TEXT_MUTED.get(), |p| p.get());
                    // Right-aligned: the rest, then its lead 2 px before
                    // it (D-437).
                    let mut right = col_x + w;
                    for (j, part) in detail_parts(text).iter().rev().enumerate() {
                        if j > 0 {
                            right -= DETAIL_LEAD_GAP;
                        }
                        let shaped = cx.text.shape_line(part, &[], color, &self.style, s);
                        let tx = ((right - shaped.width / s) * s).round() / s;
                        let ty = y + (row_height() - shaped.height / s) / 2.0;
                        cx.text.paint_line(cx.scene, &shaped, (tx, ty));
                        right = tx;
                    }
                    col_x += w + DETAIL_GAP;
                }
            }
        }
        if !dots.is_empty() || !tiles.is_empty() {
            cx.scene.push_layer();
            for (r, id) in tiles {
                let Some(Some(tile)) = self.node_tiles.get(id as usize) else {
                    continue;
                };
                cx.scene
                    .quad(Quad::fill(r, tile.fill.get()).rounded(TILE_RADIUS));
                let line = self.tile_lines.entry(tile.text.clone()).or_insert_with(|| {
                    let mut bold = self.style.clone();
                    bold.size = TILE_FONT;
                    bold.weight = 700.0;
                    cx.text
                        .shape_line(&tile.text, &[], theme::PROJECT_ICON_TEXT.get(), &bold, s)
                });
                let (w, h) = (line.width / s, line.height / s);
                let lx = ((r.x + (r.w - w) / 2.0) * s).round() / s;
                let ly = ((r.y + (r.h - h) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, line, (lx, ly));
            }
            for ((dx, dy), ring, color) in dots {
                let r = DOT / 2.0 + DOT_RING;
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(dx - DOT_RING, dy - DOT_RING, 2.0 * r, 2.0 * r),
                        ring,
                    )
                    .rounded(r),
                );
                cx.scene
                    .quad(Quad::fill(Rect::new(dx, dy, DOT, DOT), color).rounded(DOT / 2.0));
            }
        }
        cx.scene.pop_clip();
        if let Some(line) = self.hairline_rect() {
            // As faint as the editor's gutter hairline (D-228).
            cx.scene.quad(Quad::fill(line, theme::SHELL.get()));
        }
        // The foot's blur, then the scrollbar sharp over it (D-224).
        let strength = self.foot_strength();
        if let (Some(f), Some(r)) = (self.foot, self.foot_rect(bounds))
            && strength > 0.0
        {
            cx.scene.backdrop(oxide_render::Backdrop {
                bounds: r,
                clip: Rect::UNCLIPPED,
                radius: f.radius,
                tint: f.tint.get(),
                overlay: f.overlay.get(),
                from_bottom: true,
                strength,
                glass: None,
            });
        }
        let g = self.geometry();
        self.bars.draw(cx.scene, &g);
        // Repaint the horizontal bar's row when it hides (D-227).
        // The vertical bar's track then reaches the corner again.
        if let (Some(row), Some(at)) = (self.bars.h_track(&g), self.bars.h_hides_at(&g)) {
            cx.set_needs_display_in_at(row, at);
            cx.set_needs_display_in_at(self.bar_column(), at);
        }
        // Its column when the vertical bar hides (D-240).
        if let Some(at) = self.bars.v_hides_at(&g) {
            cx.set_needs_display_in_at(self.bar_column(), at);
        }

        // Keep the label cache near the viewport.
        if self.labels.len() > 4 * count + 256 {
            let keep: std::collections::HashSet<u32> = self.rows
                [first.saturating_sub(2 * count)..(first + 3 * count).min(self.rows.len())]
                .iter()
                .copied()
                .collect();
            self.labels.retain(|k, _| keep.contains(k));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        let before = self.state(None);
        let before_node = self.selected_node();
        let mut changed_from = None;
        // The drag ended, or its release never came.
        if matches!(
            event,
            Event::MouseUp { .. } | Event::MouseDown { .. } | Event::DragTaken
        ) && let Some(id) = self.drag_picture.take()
        {
            cx.close_overlay(id);
        }
        let handled = match event {
            Event::Scroll { dx, dy, precise } => {
                if *dx != 0.0 {
                    self.scroll_x_by(cx, *dx);
                }
                if *precise {
                    self.scroll_by(*dy);
                } else if *dy != 0.0 {
                    self.momentum.wheel(*dy);
                    cx.request_animation();
                }
                true
            }
            // Near the bottom: the horizontal bar shows (D-227).
            Event::MouseMoved { pos } => {
                let r = self.rows_rect();
                // Near the right edge: the vertical bar shows (D-240).
                let col = self.bar_column();
                if self.max_scroll() > 0.0 && pos.0 >= col.x - BAR {
                    let shown = self.bars.v_track(&self.geometry()).is_some();
                    self.bars.wake_v();
                    if !shown {
                        cx.set_needs_display_in(col);
                    }
                }
                if self.max_scroll_x() > 0.0 && pos.1 >= r.y + r.h - 2.0 * BAR {
                    let shown = self.h_bar_row().is_some();
                    self.bars.wake_h();
                    if !shown && let Some(row) = self.h_bar_row() {
                        cx.set_needs_display_in(row);
                        // The vertical bar's track stops short of it now.
                        cx.set_needs_display_in(self.bar_column());
                    }
                }
                false
            }
            // The scrollbar: grab its thumb, or page (D-187).
            Event::MouseDown { pos, .. } if self.bars.hit(&self.geometry(), *pos) => {
                if let Some((x, y)) = self.bars.press(&self.geometry(), *pos) {
                    self.scroll = self.snap(y);
                    let x = self.snap(x);
                    self.set_scroll_x(cx, x);
                }
                cx.set_needs_display_in(self.bar_column());
                if let Some(row) = self.h_bar_row() {
                    cx.set_needs_display_in(row);
                }
                true
            }
            Event::MouseDragged { pos } if self.bars.dragging() => {
                if let Some((x, y)) = self.bars.drag(&self.geometry(), *pos) {
                    self.scroll = self.snap(y);
                    let x = self.snap(x);
                    self.set_scroll_x(cx, x);
                }
                if let Some(row) = self.h_bar_row() {
                    cx.set_needs_display_in(row);
                }
                true
            }
            Event::MouseUp { .. } if self.bars.release() => {
                cx.set_needs_display_in(self.bar_column());
                if let Some(row) = self.h_bar_row() {
                    cx.set_needs_display_in(row);
                }
                true
            }
            // A right-click: the row selected, its menu (D-244).
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Right,
                ..
            } if self.on_menu.is_some() || self.on_menu_node.is_some() => {
                let Some(row) = self.row_at(pos.0, pos.1) else {
                    return true;
                };
                // On the selection, its menu is for all of it (D-251): the
                // row that was the main one stays selected.
                let (node, main) = (self.rows[row], self.selected_node());
                if !self.is_selected_node(node) {
                    self.clear_extra();
                } else if node != main {
                    self.extra.retain(|&n| n != node);
                    self.extra.push(main);
                }
                self.select(row);
                // A member (S22) has no file menu: its file's rows would
                // act on the file.
                if self.tree.nodes[self.rows[row] as usize].member.is_some() {
                    cx.set_needs_display();
                    return true;
                }
                let path = self.tree.root.join(self.tree.path(self.rows[row]));
                if let Some(f) = &mut self.on_menu {
                    f(cx, path, *pos);
                }
                let node = self.rows[row];
                if let Some(f) = &mut self.on_menu_node {
                    f(cx, node, *pos);
                }
                true
            }
            Event::MouseDown {
                pos, click_count, ..
            } => {
                let Some(row) = self.row_at(pos.0, pos.1) else {
                    return false;
                };
                let depth = self.level(&self.tree.nodes[self.rows[row] as usize]);
                let arrow_x = self.bounds.x + LEFT + depth * INDENT - self.scroll_x;
                let node = self.rows[row];
                let is_dir = self.tree.nodes[node as usize].is_dir;
                // A file with nested files or members (S22): its arrow
                // opens it.
                let expands = self.tree.nodes[node as usize].expands();
                // A checkable tree's box (D-436): checks the row.
                let box_x = arrow_x + ICON_X;
                if self.checks.is_some() && pos.0 >= box_x - 3.0 && pos.0 < box_x + ICON + 2.0 {
                    let on = !self.is_checked(node);
                    self.set_checked(node, on);
                    self.select(row);
                    cx.set_needs_display_in(self.row_rect(row));
                    return true;
                }
                let m = cx.modifiers();
                let on_arrow = pos.0 >= arrow_x - 4.0 && pos.0 < arrow_x + ICON + 2.0;
                // Open Directories with Single Click (D-730): a plain
                // click opens or closes it (a double-click's second
                // doesn't undo it).
                let single = self.single_click_dirs
                    && self.on_open_node.is_none()
                    && !m.super_key()
                    && !m.shift_key();
                let single_open = single && is_dir && node != 0 && !on_arrow;
                // A double-click opens a node with children when its owner
                // asks (`double_click_opens`), rather than expanding it.
                let opens = self.double_click_opens && self.on_open_node.is_some();
                if single_open && *click_count == 2 {
                    // Done by the first click.
                } else if single_open && self.on_drop.is_some() {
                    // On release, unless it's dragged.
                    self.drag = Some(Drag {
                        node,
                        start: *pos,
                        active: false,
                        target: None,
                    });
                    self.toggle_on_up = Some(node);
                } else if (is_dir
                    && ((*click_count == 2 && !single && !opens) || on_arrow || single_open))
                    || (!is_dir && expands && on_arrow)
                {
                    let expanded = self.is_expanded(row);
                    self.set_expanded(row, !expanded);
                    changed_from = Some(row);
                } else if (!is_dir || self.on_open_node.is_some()) && *click_count == 2 {
                    self.pending_open = Some(node);
                    self.pending_preview = None;
                } else if self.on_drop.is_some() && node != 0 && *click_count == 1 {
                    self.drag = Some(Drag {
                        node,
                        start: *pos,
                        active: false,
                        target: None,
                    });
                }
                // Several rows (D-251): ⌘ adds or removes one, ⇧ a range.
                // A file clicked once: previewed, if the owner wants it
                // (D-587); not when adding to the selection.
                if self.on_preview.is_some()
                    && !is_dir
                    && *click_count == 1
                    && !m.super_key()
                    && !m.shift_key()
                {
                    self.pending_preview = Some((node, false));
                }
                if self.multi && *click_count == 1 && m.super_key() {
                    let main = self.rows[self.selected];
                    if self.is_selected_node(node) && !(self.extra.is_empty() && main == node) {
                        self.extra.retain(|&n| n != node);
                        if main == node {
                            // Another selected row becomes the main one.
                            let next = self.extra.pop().unwrap_or(node);
                            if let Some(r) = self.rows.iter().position(|&n| n == next) {
                                self.select(r);
                            }
                        }
                    } else if !self.is_selected_node(node) {
                        self.extra.push(main);
                        self.select(row);
                    }
                    self.anchor = Some(node);
                    self.drag = None;
                    self.invalidate_changes(cx, &before, changed_from);
                    return true;
                }
                if self.multi && *click_count == 1 && m.shift_key() {
                    self.select_range_to(row);
                    self.drag = None;
                    self.invalidate_changes(cx, &before, changed_from);
                    return true;
                }
                // Without drags there's no release to wait for.
                if self.on_drop.is_some() && self.is_selected_node(node) && !self.extra.is_empty() {
                    // Kept for a drag; cleared on release otherwise.
                    self.clear_on_up = true;
                    // This row becomes the main one; the one that was
                    // stays selected.
                    let main = self.rows[self.selected];
                    if main != node {
                        self.extra.retain(|&n| n != node);
                        self.extra.push(main);
                    }
                } else {
                    self.clear_extra();
                }
                self.select(row);
                true
            }
            // Dragging a row (D-248): the folder it would go into shows.
            Event::MouseDragged { pos } if self.drag.is_some() => {
                let (node, start, active, was) = {
                    let d = self.drag.as_ref().unwrap();
                    (d.node, d.start, d.active, d.target)
                };
                let moved = (pos.0 - start.0).hypot(pos.1 - start.1) >= DRAG_START;
                if active || moved {
                    if !active {
                        // Out of the window, they go on to other apps.
                        let files = self
                            .dragged(node)
                            .into_iter()
                            .map(|n| self.tree.root.join(self.tree.path(n)))
                            .collect();
                        cx.set_dragged_files(files);
                        let picture = self.picture_of(node);
                        // In the window: past its edge the system's drag
                        // has its own.
                        self.drag_picture = Some(cx.show_overlay(
                            picture,
                            drag_picture_at(*pos),
                            crate::kit::OverlayOptions {
                                placement: crate::kit::Placement::At,
                                dismiss_on_outside_click: false,
                                window: crate::kit::OverlayWindow::InWindow,
                                ..Default::default()
                            },
                        ));
                    } else if let Some(id) = self.drag_picture {
                        cx.move_overlay(id, drag_picture_at(*pos));
                    }
                    let target = self.drop_target_at(*pos, node);
                    if let Some(d) = &mut self.drag {
                        d.active = true;
                        d.target = target;
                    }
                    if target != was {
                        self.repaint_node(cx, was);
                        self.repaint_node(cx, target);
                    }
                }
                true
            }
            Event::MouseUp { pos, .. } if self.drag.is_some() => {
                let d = self.drag.take().unwrap();
                let b = cx.bounds();
                let outside =
                    pos.0 < b.x || pos.0 >= b.x + b.w || pos.1 < b.y || pos.1 >= b.y + b.h;
                if d.active && d.target.is_none() && outside && self.on_drop_out.is_some() {
                    let files: Vec<PathBuf> = self
                        .dragged(d.node)
                        .into_iter()
                        .map(|n| self.tree.root.join(self.tree.path(n)))
                        .collect();
                    if let Some(f) = &mut self.on_drop_out {
                        f(cx, files, *pos);
                    }
                    self.toggle_on_up = None;
                    return true;
                }
                if let Some(dir) = d.target {
                    self.repaint_node(cx, Some(dir));
                    let from: Vec<PathBuf> = self
                        .dragged(d.node)
                        .into_iter()
                        .filter(|&n| self.tree.nodes[n as usize].parent != dir)
                        .map(|n| self.tree.root.join(self.tree.path(n)))
                        .collect();
                    let to = self.tree.root.join(self.tree.path(dir));
                    if let Some(f) = &mut self.on_drop {
                        f(cx, from, to);
                    }
                } else if !d.active && std::mem::take(&mut self.clear_on_up) {
                    // A plain click on a selected row, not dragged: it alone.
                    self.clear_extra();
                }
                // A folder clicked once, not dragged (D-730).
                if let Some(n) = self.toggle_on_up.take()
                    && !d.active
                    && let Some(row) = self.rows.iter().position(|&r| r == n)
                {
                    let expanded = self.is_expanded(row);
                    self.set_expanded(row, !expanded);
                    changed_from = Some(row);
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::DragTaken => {
                let target = self.drag.take().and_then(|d| d.target);
                self.repaint_node(cx, target);
                self.toggle_on_up = None;
                self.clear_on_up = false;
                true
            }
            Event::FilesOver { pos, drag } => {
                changed_from = self.files_held(cx, *pos, &drag.files);
                true
            }
            Event::FilesLeft => {
                let target = self.files_over.take().and_then(|o| o.target);
                self.repaint_node(cx, target);
                true
            }
            Event::FilesDropped { pos, drag } => {
                if let Some(dir) = self.files_target(*pos, &drag.files) {
                    let to = self.tree.root.join(self.tree.path(dir));
                    let mut files = drag.files.clone();
                    let f = if drag.own {
                        files.retain(|f| f.parent() != Some(to.as_path()));
                        &mut self.on_drop
                    } else {
                        &mut self.on_files
                    };
                    if let Some(f) = f {
                        f(cx, files, to);
                    }
                }
                true
            }
            Event::KeyDown(key) => self.key(cx, key),
            // A Space some input methods commit (D-587).
            Event::Ime(winit::event::Ime::Commit(t)) if t == " " && self.space_preview(cx) => true,
            Event::Ime(ime) => self.search_input(&WindowEvent::Ime(ime.clone())),
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display_in(self.row_rect(self.selected));
                if self.search.is_some() {
                    // The caret shows (solid at first) or goes.
                    self.blink_epoch = std::time::Instant::now();
                    cx.set_needs_display_in(self.search_field_rect());
                }
                true
            }
            _ => false,
        };
        self.invalidate_changes(cx, &before, changed_from);
        if self.state(changed_from) != before {
            cx.accessibility_changed();
        }
        self.notify_select(cx, before_node);
        self.flush_open(cx);
        handled
    }

    fn takes_files(&self) -> bool {
        self.on_files.is_some()
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        self.bounds = cx.bounds();
        if self.deletes(action)
            && let Some(f) = &mut self.on_delete
        {
            f(cx);
            // A frame, for the owner to act on it.
            cx.set_needs_display_in(self.row_rect(self.selected));
            return true;
        }
        let before = self.state(None);
        let before_node = self.selected_node();
        let (handled, changed_from) = self.command(action);
        if handled {
            self.invalidate_changes(cx, &before, changed_from);
            if self.state(changed_from) != before {
                cx.accessibility_changed();
            }
            self.notify_select(cx, before_node);
        }
        self.flush_open(cx);
        handled
    }

    fn validate(&self, action: &Action) -> bool {
        use crate::kit::actions::*;
        [
            MOVE_DOWN,
            MOVE_UP,
            MOVE_LEFT,
            MOVE_RIGHT,
            PAGE_DOWN,
            PAGE_UP,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_END_OF_DOCUMENT,
            INSERT_NEWLINE,
            EXPAND_ALL,
            COLLAPSE_ALL,
        ]
        .contains(action)
            || self.deletes(action)
            || (self.search.is_some() && (*action == CANCEL || TextInput::validates(action)))
    }

    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let d = self
            .wheel_rest
            .take(self.momentum.step_at(dt, crate::anim::WHEEL_RATE));
        if d != 0.0 {
            let before = self.scroll;
            self.scroll_by(d);
            self.wheel_rest.keep(d, self.scroll - before);
            if self.scroll != before {
                self.scroll_rows(cx, before - self.scroll);
            }
        }
        self.momentum.velocity != 0.0
    }

    /// A row whose label runs past the view's right edge, in full
    /// (D-230): its icon and label over it, past the edge.
    fn expansion(&self, pos: (f32, f32)) -> Option<crate::kit::widgets::Expansion> {
        if !self.expanding {
            return None;
        }
        let row = self.row_at(pos.0, pos.1)?;
        let id = self.rows[row];
        let node = &self.tree.nodes[id as usize];
        let line = self.labels.get(&id)?;
        let s = if self.label_scale > 0.0 {
            self.label_scale
        } else {
            1.0
        };
        let b = self.bounds;
        let indent = LEFT + self.level(node) * INDENT;
        let icon_x = b.x + indent + self.icon_x() - self.scroll_x;
        let iconless = self.label_x(id) == self.icon_x();
        let label_x = b.x + indent + self.label_x(id) - self.scroll_x;
        let right = label_x + line.width / s + 8.0;
        if right <= b.x + b.w {
            return None;
        }
        // From just before the icon (or the view's left edge).
        let x0 = (icon_x - 4.0).max(b.x);
        let r = self.rows_rect();
        // The row's highlight's box: a pixel in from the row (D-239).
        let y = r.y + self.lead() + row as f32 * row_height() - self.scroll + 1.0;
        let h = row_height() - 2.0;
        let own = self.node_spans.get(id as usize).and_then(|s| s.clone());
        let (text, spans, color) = if let Some(spans) = own {
            (node.name.to_string(), spans, theme::UI_TEXT.get())
        } else if id == 0 {
            let text = format!("{}  {}", node.name, self.root_path);
            let n = node.name.len();
            let spans = vec![
                (
                    0..n,
                    oxide_render::SpanStyle {
                        color: theme::UI_TEXT.get(),
                        bold: true,
                        ..Default::default()
                    },
                ),
                (
                    n..text.len(),
                    oxide_render::SpanStyle {
                        color: theme::UI_TEXT_SECONDARY.get(),
                        ..Default::default()
                    },
                ),
            ];
            (text, spans, theme::UI_TEXT.get())
        } else {
            let color = self
                .colors
                .get(&self.tree.path(id))
                .map_or(theme::UI_TEXT.get(), |p| p.get());
            (node.name.to_string(), Vec::new(), color)
        };
        Some(crate::kit::widgets::Expansion {
            key: id as u64,
            rect: Rect::new(x0, y, right - x0, h),
            background: if row == self.selected && self.drawn_focused {
                SELECTION_FOCUSED.get()
            } else if row == self.selected {
                SELECTION_UNFOCUSED.get()
            } else {
                theme::PANEL.get()
            },
            // Rounded as the highlight; outlined past the view's edge
            // unless it's the selection (D-239).
            radius: 4.0,
            border: (row != self.selected).then_some((b.x + b.w, theme::SHELL.get())),
            icon: (!iconless).then(|| {
                (
                    self.icon(id, node),
                    Rect::new(icon_x - x0, (h - ICON) / 2.0, ICON, ICON),
                )
            }),
            text,
            spans,
            color,
            style: self.style.clone(),
            text_x: label_x - x0,
        })
    }

    fn backdrop_area(&self, frame: Rect) -> Option<Rect> {
        if self.foot_strength() > 0.0 {
            self.foot_rect(frame)
        } else {
            None
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn claims(&self, pos: (f32, f32)) -> bool {
        self.bars.hit(&self.geometry(), pos)
    }

    /// Typing starts speed search, so IME is on while the tree has focus.
    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        Some(match &self.search {
            Some(s) => s.caret_rect,
            None => self.row_rect(self.selected),
        })
    }

    /// A row's state in words (D-1039), over its icon; its badges', over
    /// the rest of it.
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        if self.node_states.is_empty() && self.badges.is_empty() {
            return None;
        }
        let id = *self.rows.get(self.row_at(pos.0, pos.1)?)?;
        let badges = self.badge_text(id);
        let Some(state) = self.node_state(id) else {
            return badges;
        };
        let text = &state.text;
        let node = &self.tree.nodes[id as usize];
        let x = self.bounds.x + LEFT + self.level(node) * INDENT - self.scroll_x + self.icon_x();
        let over = !text.is_empty() && pos.0 >= x && pos.0 < x + ICON;
        over.then(|| text.clone()).or(badges)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        self.bounds = cx.bounds;
        cx.node.set_role(Role::Tree);
        cx.node.set_label(self.label.as_str());
        if self.multi {
            cx.node.set_multiselectable();
        }
        cx.node.add_action(AkAction::Focus);
        if let Some(search) = &self.search {
            let mut field = accesskit::Node::new(Role::SearchInput);
            field.set_label("Search for");
            field.set_value(search.display().0);
            field.set_bounds(cx.rect(Rect::new(
                self.bounds.x,
                self.bounds.y + self.inset_top,
                self.bounds.w,
                SEARCH_HEIGHT,
            )));
            cx.add_virtual_child(u32::MAX, field);
        }
        // Rows within a page of the viewport (D-024).
        let page = (self.viewport_height() / row_height()) as usize + 1;
        let first = self.first_row();
        for row in first.saturating_sub(page)..(first + 2 * page).min(self.rows.len()) {
            let id = self.rows[row];
            let node = &self.tree.nodes[id as usize];
            let mut item = accesskit::Node::new(Role::TreeItem);
            item.set_label(&*node.name);
            let state = self.node_state(id).map(|s| s.text.clone());
            let state = state.filter(|t| !t.is_empty());
            let words: Vec<String> = state.into_iter().chain(self.badge_text(id)).collect();
            if !words.is_empty() {
                item.set_description(words.join(", "));
            }
            item.set_level(self.level(node) as usize + 1);
            item.set_selected(self.is_selected_node(id));
            let top = self.rows_rect().y + self.lead();
            let y = top + row as f32 * row_height() - self.scroll;
            item.set_bounds(cx.rect(Rect::new(self.bounds.x, y, self.bounds.w, row_height())));
            item.add_action(AkAction::Focus);
            item.add_action(AkAction::Click);
            item.add_action(AkAction::ScrollIntoView);
            if node.expands() {
                item.set_expanded(self.expanded[id as usize]);
                item.add_action(if self.expanded[id as usize] {
                    AkAction::Collapse
                } else {
                    AkAction::Expand
                });
            }
            // Local ids are node ids: stable while the tree is unchanged.
            cx.add_virtual_child(id, item);
        }
        cx.set_virtual_focus(if self.search.is_some() {
            u32::MAX
        } else {
            self.rows[self.selected]
        });
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: AkAction,
        virtual_child: Option<u32>,
    ) -> bool {
        let Some(node) = virtual_child.filter(|&n| n != u32::MAX) else {
            return false;
        };
        let Some(row) = self.rows.iter().position(|&r| r == node) else {
            return false;
        };
        let before = self.state(None);
        let before_node = self.selected_node();
        let mut changed_from = None;
        match action {
            AkAction::Focus | AkAction::Click | AkAction::ScrollIntoView => {
                cx.request_focus();
                self.select(row);
            }
            AkAction::Expand => {
                self.set_expanded(row, true);
                changed_from = Some(row);
            }
            AkAction::Collapse => {
                self.set_expanded(row, false);
                changed_from = Some(row);
            }
            _ => return false,
        }
        self.invalidate_changes(cx, &before, changed_from);
        self.notify_select(cx, before_node);
        true
    }

    crate::impl_as_any!();
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {

    /// A path takes its own colour, else its nearest folder's subtree
    /// colour (ignored folders, S15).
    #[test]
    fn subtree_colors_reach_what_a_folder_holds() {
        use super::*;
        use crate::theme::{Paint, VCS_IGNORED, VCS_MODIFIED};
        let own: HashMap<String, Paint> =
            [("target/keep.rs".to_string(), VCS_MODIFIED.into())].into();
        let sub: HashMap<String, Paint> = [("target".to_string(), VCS_IGNORED.into())].into();
        let c = |p| TreeView::color_of(&own, &sub, p);
        assert_eq!(c("target"), Some(VCS_IGNORED.into()));
        assert_eq!(c("target/debug/x"), Some(VCS_IGNORED.into()));
        assert_eq!(c("target/keep.rs"), Some(VCS_MODIFIED.into()));
        assert_eq!(c("targets"), None);
        assert_eq!(c("src/main.rs"), None);
    }

    /// Folders from elsewhere (S12: Scratches and Consoles) show after
    /// the root at its level, with absolute paths, found by path, kept
    /// open through a new tree, and collapsing the root leaves them.
    #[test]
    fn mounted_folders_follow_the_root() {
        use super::*;
        let base = std::env::temp_dir().join(format!("oxide-tree-mount-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, other) = (base.join("proj"), base.join("scratches"));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "").unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("scratch.txt"), "").unwrap();
        let rules = ScanRules::default();
        let mut t = FileTree::scan_rules(&root, &rules).unwrap();
        let top = t.mount("Scratches and Consoles", &other, None, false, &rules);
        let inner = t.mount("Scratches", &other, Some(top), true, &rules);
        let file = t.find(&other.join("scratch.txt")).unwrap();
        assert_eq!(t.nodes[file as usize].parent, inner);
        assert_eq!(t.root.join(t.path(file)), other.join("scratch.txt"));
        assert!(t.is_mounted(file) && !t.is_mounted(1));
        let mut v = TreeView::new(t.clone());
        let names = |v: &TreeView| -> Vec<String> {
            v.rows
                .iter()
                .map(|&r| v.tree.nodes[r as usize].name.to_string())
                .collect()
        };
        assert_eq!(names(&v), ["proj", "src", "Scratches and Consoles"]);
        v.set_expanded(2, true);
        v.set_expanded(3, true);
        assert_eq!(
            names(&v),
            [
                "proj",
                "src",
                "Scratches and Consoles",
                "Scratches",
                "scratch.txt"
            ]
        );
        v.set_expanded(0, false);
        assert_eq!(
            names(&v),
            ["proj", "Scratches and Consoles", "Scratches", "scratch.txt"]
        );
        v.set_expanded(0, true);
        // Selecting a node under a mount opens its folders.
        let mut w = TreeView::new(t.clone());
        w.select_node(file);
        assert_eq!(w.node_name(w.selected_node()), Some("scratch.txt"));
        // A new tree keeps them open (by their absolute paths).
        let mut t2 = t.pruned(&|_, _| false);
        assert!(t2.mounts.is_empty(), "pruning drops mounts");
        let top = t2.mount("Scratches and Consoles", &other, None, false, &rules);
        t2.mount("Scratches", &other, Some(top), true, &rules);
        v.set_tree(t2);
        assert_eq!(
            names(&v),
            [
                "proj",
                "src",
                "Scratches and Consoles",
                "Scratches",
                "scratch.txt"
            ]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Folder kinds (D-382): a profile's from names and siblings, excluded
    /// ones listed but not read until expanded, hidden ones left out, and
    /// marks over both.
    #[test]
    fn folders_have_kinds_and_excluded_ones_load_when_expanded() {
        let root = std::env::temp_dir().join(format!("oxide-tree-kinds-{}", line!()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["src", "tests", "target/debug/deps", ".git", "gen", "docs"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("project.manifest"), "").unwrap();
        std::fs::write(root.join("src/main.rs"), "").unwrap();
        std::fs::write(root.join("target/debug/out"), "").unwrap();
        fn by_manifest(name: &str, siblings: &[&str]) -> Option<FolderKind> {
            if !siblings.contains(&"project.manifest") {
                return None;
            }
            match name {
                "src" => Some(FolderKind::Sources),
                "tests" => Some(FolderKind::TestSources),
                _ => None,
            }
        }
        let mut rules = ScanRules {
            hidden: vec![".git".into()],
            excluded: vec!["target".into()],
            kind_of: vec![by_manifest],
            ..Default::default()
        };
        rules
            .marks
            .insert("gen".into(), Some(FolderKind::GeneratedSources));
        rules
            .marks
            .insert("docs".into(), Some(FolderKind::Excluded));
        let tree = FileTree::scan_rules(&root, &rules).unwrap();
        let kind = |t: &FileTree, path: &str| {
            let id = t.find(&root.join(path)).unwrap();
            (t.nodes[id as usize].kind, t.nodes[id as usize].unloaded)
        };
        assert!(tree.find(&root.join(".git")).is_none(), "hidden");
        assert_eq!(kind(&tree, "src"), (Some(FolderKind::Sources), false));
        assert_eq!(kind(&tree, "tests"), (Some(FolderKind::TestSources), false));
        assert_eq!(
            kind(&tree, "gen"),
            (Some(FolderKind::GeneratedSources), false)
        );
        assert_eq!(kind(&tree, "docs"), (Some(FolderKind::Excluded), true));
        assert_eq!(kind(&tree, "target"), (Some(FolderKind::Excluded), true));
        assert!(
            tree.find(&root.join("target/debug")).is_none(),
            "not read yet"
        );

        // Expanding it reads one level; its folders wait in turn.
        let mut view = TreeView::new(tree);
        view.set_scan_rules(rules.clone());
        let row = view
            .rows
            .iter()
            .position(|&r| view.tree.nodes[r as usize].name.as_ref() == "target")
            .unwrap();
        view.set_expanded(row, true);
        assert_eq!(
            kind(&view.tree, "target"),
            (Some(FolderKind::Excluded), false)
        );
        assert_eq!(kind(&view.tree, "target/debug"), (None, true));
        let debug = view
            .rows
            .iter()
            .position(|&r| view.tree.nodes[r as usize].name.as_ref() == "debug")
            .unwrap();
        view.set_expanded(debug, true);
        assert!(view.tree.find(&root.join("target/debug/out")).is_some());
        assert!(view.tree.find(&root.join("target/debug/deps")).is_some());

        // A rescan keeps the open excluded folders open, read again.
        view.set_tree(FileTree::scan_rules(&root, &rules).unwrap());
        assert!(view.tree.find(&root.join("target/debug/out")).is_some());

        // Unmarking a profile's kind.
        rules.marks.insert("src".into(), None);
        let tree = FileTree::scan_rules(&root, &rules).unwrap();
        assert_eq!(kind(&tree, "src"), (None, false));
        let _ = std::fs::remove_dir_all(&root);
    }
    use super::*;

    /// `*.ext` in the exclusions: such folders are items, unopened.
    #[test]
    fn bundles_are_items() {
        let root = std::env::temp_dir().join(format!(
            "oxide-bundles-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("App.bundlex/inside")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("App.bundlex/inside/x"), "").unwrap();
        let t = FileTree::scan_with(&root, &["*.bundlex"]).unwrap();
        let b = t.nodes.iter().find(|n| &*n.name == "App.bundlex").unwrap();
        assert!(!b.is_dir && b.children.is_empty());
        assert!(t.nodes.iter().any(|n| &*n.name == "src" && n.is_dir));
        assert!(!t.nodes.iter().any(|n| &*n.name == "inside"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_symbol_tree_opens_any_node_and_selects_through_ancestors() {
        use crate::kit::{WidgetTree, actions};
        let node = |name: &str, parent: u32, children: Vec<u32>, depth: u16| Node {
            name: name.into(),
            parent,
            children,
            is_dir: true,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        };
        let tree = FileTree {
            root: PathBuf::from("/x/a.rs"),
            nodes: vec![
                node("a.rs", 0, vec![1], 0),
                node("impl A", 0, vec![2], 1),
                Node {
                    is_dir: false,
                    ..node("f()", 1, vec![], 2)
                },
            ],
            mounts: Vec::new(),
        };
        let opened: std::rc::Rc<std::cell::RefCell<Vec<u32>>> = Default::default();
        let o = opened.clone();
        let mut view = TreeView::new(tree).on_open_node(move |_, n| o.borrow_mut().push(n));
        // Collapsed: `f()` isn't a row until it's selected.
        assert_eq!(view.row_count(), 2);
        view.select_node(2);
        assert_eq!(view.row_count(), 3, "its parent expanded");
        assert_eq!(view.selected_node(), 2);
        // Enter opens even a node with children (`impl A`).
        let mut t = WidgetTree::new();
        let id = t.add(view);
        t.set_root(id);
        t.layout((300.0, 300.0), 1.0, &mut oxide_render::TextSystem::new());
        t.set_focus(Some(id));
        t.perform_action(&actions::MOVE_UP);
        t.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(*opened.borrow(), [1]);
    }

    /// Moving the speed search's caret, or selecting in it, repaints the
    /// field: only its text changing used to (issue #37, D-1797036962).
    #[test]
    fn moving_the_search_caret_repaints_the_field() {
        use crate::kit::{WidgetTree, actions};
        use oxide_render::{Scene, TextSystem};
        let mut text = TextSystem::new();
        let mut scene = Scene::new(1.0);
        let mut view = sample();
        view.expand_all();
        view.search = Some(TextInput {
            text: ".rs".into(),
            caret: 3,
            ..Default::default()
        });
        view.search_edited();
        let mut t = WidgetTree::new();
        let id = t.add(view);
        t.set_root(id);
        t.layout((300.0, 300.0), 1.0, &mut text);
        t.set_focus(Some(id));
        t.paint(&mut scene, &mut text);
        assert_eq!(
            t.paint(&mut scene, &mut text),
            Some(vec![]),
            "nothing dirty"
        );
        let field = t.get_mut_quiet::<TreeView>(id).unwrap().search_field_rect();
        for (action, caret, anchor) in [
            (actions::MOVE_LEFT, 2, None),
            (actions::MOVE_LEFT_SEL, 1, Some(2)),
        ] {
            assert_eq!(t.perform_action(&action), Some(id));
            let v = t.get_mut_quiet::<TreeView>(id).unwrap();
            let s = v.search.as_ref().unwrap();
            assert_eq!((s.caret, s.anchor), (caret, anchor));
            let damage = t.paint(&mut scene, &mut text).expect("a partial paint");
            assert!(
                damage.iter().any(|r| r.intersect(&field) == field),
                "{action:?} repaints the field: {damage:?}"
            );
        }
    }

    /// The window coming back shows the search caret solid: the blink
    /// restarts though the tree gets no `FocusGained` (D-1797036962).
    #[test]
    fn the_search_caret_shows_when_the_window_returns() {
        use crate::kit::WidgetTree;
        use oxide_render::{Scene, TextSystem};
        use std::time::{Duration, Instant};
        let mut text = TextSystem::new();
        let mut scene = Scene::new(1.0);
        let mut view = sample();
        view.search = Some(TextInput {
            text: "x".into(),
            caret: 1,
            ..Default::default()
        });
        view.search_edited();
        let mut t = WidgetTree::new();
        let id = t.add(view);
        t.set_root(id);
        t.layout((300.0, 300.0), 1.0, &mut text);
        t.set_focus(Some(id));
        t.set_window_focused(true);
        t.paint(&mut scene, &mut text);
        // Away mid-blink, in an off phase.
        t.set_window_focused(false);
        t.invalidate_all();
        t.paint(&mut scene, &mut text);
        let away = Instant::now() - Duration::from_millis(600);
        t.get_mut_quiet::<TreeView>(id).unwrap().blink_epoch = away;
        // Back: the host repaints the focused widget, nothing more.
        t.set_window_focused(true);
        let frame = t.frame(id);
        t.invalidate(frame);
        t.paint(&mut scene, &mut text);
        let epoch = t.get_mut_quiet::<TreeView>(id).unwrap().blink_epoch;
        assert!(epoch > away, "the blink restarted");
        assert!(epoch.elapsed() < theme::motion::CARET_BLINK, "on phase");
    }

    /// Rows' tints are resolved colours: a theme switch asks for them
    /// again, so they take the new theme's (D-739).
    #[test]
    fn tints_follow_a_theme_switch() {
        use crate::kit::Widget;
        let mut v = sample();
        v.set_tints(Some(std::rc::Rc::new(|_: &str, _: bool| {
            Some(oxide_render::Color::hex(0x112233))
        })));
        v.tints.insert(3, Some(oxide_render::Color::hex(0x112233)));
        v.theme_changed();
        assert!(v.tints.is_empty());
    }

    /// `double_click_opens`: a double-click on a node with children opens
    /// it rather than expanding it; without, it expands.
    #[test]
    fn a_double_click_opens_a_parent_when_asked() {
        use crate::kit::WidgetTree;
        for opens in [false, true] {
            let opened: std::rc::Rc<std::cell::RefCell<Vec<u32>>> = Default::default();
            let o = opened.clone();
            let mut view = sample().on_open_node(move |_, n| o.borrow_mut().push(n));
            if opens {
                view = view.double_click_opens();
            }
            let mut t = WidgetTree::new();
            let id = t.add(view);
            t.set_root(id);
            t.layout((300.0, 300.0), 1.0, &mut oxide_render::TextSystem::new());
            // Row 1 is `a` (the root is row 0); clicked well right of its
            // arrow.
            let r = t.get_mut_quiet::<TreeView>(id).unwrap().row_rect(1);
            let at = (r.x + 150.0, r.y + r.h / 2.0);
            t.mouse_down(at, winit::event::MouseButton::Left, 1);
            t.mouse_up(at, winit::event::MouseButton::Left);
            t.mouse_down(at, winit::event::MouseButton::Left, 2);
            t.mouse_up(at, winit::event::MouseButton::Left);
            let v = t.get_mut_quiet::<TreeView>(id).unwrap();
            if opens {
                assert_eq!(*opened.borrow(), [1]);
                assert!(!v.is_expanded(1), "not expanded");
            } else {
                assert!(opened.borrow().is_empty());
                assert!(v.is_expanded(1), "expanded");
            }
        }
    }

    /// root/{a/{x, y}, b/{z}, f}
    fn sample() -> TreeView {
        let mut nodes = vec![Node {
            name: "root".into(),
            parent: 0,
            children: vec![1, 2, 3],
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }];
        let mut add = |name: &str, parent: u32, is_dir: bool, depth: u16, children: Vec<u32>| {
            nodes.push(Node {
                name: name.into(),
                parent,
                children,
                is_dir,
                depth,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            });
        };
        add("a", 0, true, 1, vec![4, 5]); // 1
        add("b", 0, true, 1, vec![6]); // 2
        add("f.rs", 0, false, 1, vec![]); // 3
        add("x.rs", 1, false, 2, vec![]); // 4
        add("y.rs", 1, false, 2, vec![]); // 5
        add("z.rs", 2, false, 2, vec![]); // 6
        TreeView::new(FileTree {
            root: PathBuf::from("root"),
            nodes,
            mounts: Vec::new(),
        })
    }

    /// A tree in a taller page that scrolls (D-1141): the keys move the
    /// selection past the page's view, and the page follows it; a
    /// command that doesn't move it (Expand All) doesn't scroll back.
    #[test]
    fn a_page_scrolls_to_the_row_the_keys_select() {
        use crate::kit::actions::*;
        use crate::kit::widgets::{Panel, ScrollView, scroll_view};
        let mut nodes = vec![Node {
            name: "root".into(),
            parent: 0,
            children: (1..=60).collect(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }];
        for i in 1..=60 {
            nodes.push(Node {
                name: format!("f{i}.rs").into(),
                parent: 0,
                children: Vec::new(),
                is_dir: false,
                depth: 1,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            });
        }
        let view = TreeView::new(FileTree {
            root: PathBuf::from("root"),
            nodes,
            mounts: Vec::new(),
        });
        let mut tree = crate::kit::WidgetTree::new();
        let root = tree.add(Panel::new(taffy::Style::default()));
        tree.set_root(root);
        let (scroll, doc) = scroll_view(&mut tree, root, taffy::Style::default());
        if let Some(v) = tree.get_mut::<ScrollView>(scroll) {
            v.style.size.height = taffy::Dimension::length(200.0);
            v.style.size.width = taffy::Dimension::length(300.0);
        }
        let page = tree.add_child(
            doc,
            Panel::new(taffy::Style {
                size: taffy::Size {
                    width: taffy::Dimension::percent(1.0),
                    height: taffy::Dimension::length(1000.0),
                },
                ..Default::default()
            }),
        );
        let id = tree.add_child(page, view);
        tree.set_focus(Some(id));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 300.0), 1.0, &mut text);
        let offset = |tree: &mut crate::kit::WidgetTree| {
            tree.get_mut_quiet::<ScrollView>(scroll).unwrap().offset().1
        };
        assert_eq!(offset(&mut tree), 0.0);
        for _ in 0..20 {
            tree.perform_action(&MOVE_DOWN);
            tree.layout((300.0, 300.0), 1.0, &mut text);
        }
        let local = tree
            .get_mut_quiet::<TreeView>(id)
            .unwrap()
            .selection_rect()
            .unwrap();
        let f = tree.frame(id);
        let sel = Rect::new(f.x + local.x, f.y + local.y, local.w, local.h);
        let sf = tree.frame(scroll);
        assert!(offset(&mut tree) > 0.0, "the page scrolled");
        assert!(
            sel.y >= sf.y - 0.5 && sel.y + sel.h <= sf.y + sf.h + 0.5,
            "the row shows: {sel:?} in {sf:?}"
        );
        // Scrolled back to the top by hand, a command that leaves the
        // selection where it is doesn't bring it back.
        tree.get_mut::<ScrollView>(scroll)
            .unwrap()
            .set_offset_y(0.0);
        tree.layout((300.0, 300.0), 1.0, &mut text);
        tree.perform_action(&EXPAND_ALL);
        assert_eq!(offset(&mut tree), 0.0);
    }

    /// A header and a footer over the view (D-223): rows start below the
    /// header, scroll under it, and a row scrolled into view clears both;
    /// the last rows can still reach the bottom.
    #[test]
    fn insets_keep_rows_clear_of_a_header_and_footer() {
        let mut v = sample();
        v.set_expanded(1, true);
        v.set_expanded(4, true);
        let h = row_height();
        // Seven rows, a viewport of three and a half under a header of one.
        v.bounds = Rect::new(0.0, 0.0, 200.0, 4.5 * h);
        v.set_inset_top(h);
        v.set_inset_bottom(h / 2.0);
        assert_eq!(v.row_at(10.0, h / 2.0), None, "under the header: none");
        assert_eq!(v.row_at(10.0, h + 1.0), Some(0), "the first row below it");
        assert!(v.more_below());
        v.select(3);
        // Row 3's bottom (5 rows down, header included) above the footer.
        assert_eq!(v.scroll, 4.0 * h + h / 2.0 + h - 4.5 * h);
        v.select(6);
        assert_eq!(v.scroll, v.max_scroll(), "the end, past the footer");
        assert_eq!(v.max_scroll(), h + 7.0 * h - 4.5 * h);
        assert!(!v.more_below());
        v.select(1);
        assert_eq!(v.scroll, h, "row 1 just below the header");
        assert_eq!(v.row_at(10.0, h + 1.0), Some(1));
    }

    /// The foot's strength is the scroll left over its height (D-226):
    /// full until the last `height` px, then fading to nothing at the end;
    /// it blurs only its strip, and nothing at the end.
    #[test]
    fn the_foot_fades_with_the_scroll_left() {
        use crate::kit::Widget;
        let mut v = sample();
        v.set_expanded(1, true);
        v.set_expanded(4, true);
        let h = row_height();
        // Seven rows in a view of four: three rows to scroll.
        v.bounds = Rect::new(0.0, 0.0, 200.0, 4.0 * h);
        v.set_foot(
            20.0,
            16.0,
            crate::theme::Paint::Fixed(oxide_render::Color::TRANSPARENT),
            crate::theme::Paint::Fixed(oxide_render::Color::TRANSPARENT),
        );
        assert_eq!(v.max_scroll(), 3.0 * h);
        assert_eq!(v.foot_strength(), 1.0);
        let frame = v.bounds;
        assert_eq!(
            v.backdrop_area(frame),
            Some(Rect::new(0.0, 4.0 * h - 20.0, 200.0, 20.0)),
            "only its strip"
        );
        for (left, strength) in [(20.0, 1.0), (15.0, 0.75), (5.0, 0.25), (0.0, 0.0)] {
            v.scroll = v.max_scroll() - left;
            assert_eq!(v.foot_strength(), strength, "{left} px left");
        }
        assert_eq!(v.backdrop_area(frame), None, "at the end: nothing blurred");
    }

    /// A long name on a row with details (lines added and removed) is
    /// clipped short of them; scrolled all the way, its end shows clear
    /// of them (D-368).
    #[test]
    fn long_names_scroll_out_from_under_their_details() {
        use crate::kit::WidgetTree;
        let mut view = sample();
        view.tree.nodes[3].name = "a_very_long_file_name_that_runs_on_past_the_counts.rs".into();
        let mut details = vec![None; view.tree.nodes.len()];
        details[3] = Some(vec!["+120".to_string(), "\u{2212}4".to_string()]);
        view.set_node_details(details);
        view.expand_all();
        let mut tree = WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        tree.layout((220.0, 200.0), 1.0, &mut text);
        tree.invalidate_all();
        tree.paint(&mut scene, &mut text);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        let b = v.bounds;
        let details_left = v.details_left(b).unwrap();
        let label_w = v.labels.get(&3).expect("shaped").width;
        v.scroll_x = v.max_scroll_x();
        let row = v.rows.iter().position(|&n| n == 3).unwrap();
        let _ = row;
        let node = v.tree.nodes[3].clone();
        let indent = LEFT + v.level(&node) * INDENT;
        let end = b.x + indent + v.label_x(3) + label_w - v.scroll_x;
        assert!(
            end <= details_left - 8.0,
            "scrolled all the way, the name ends ({end}) clear of the details ({details_left})"
        );
    }

    /// A row with text only in the last detail column (a session's
    /// time beside files' counts) keeps the empty columns' room for its
    /// name (D-1092); a row with none stops nowhere.
    #[test]
    fn names_stop_at_their_own_first_detail() {
        let mut view = sample();
        let mut details = vec![None; view.tree.nodes.len()];
        details[2] = Some(vec![String::new(), "5m".to_string()]);
        details[3] = Some(vec!["+120".to_string(), "\u{2212}4".to_string()]);
        view.set_node_details(details);
        let (d, w) = (&view.node_details, [30.0, 20.0]);
        assert_eq!(row_details_left(d, &w, 3, 100.0), Some(100.0));
        assert_eq!(
            row_details_left(d, &w, 2, 100.0),
            Some(100.0 + 30.0 + DETAIL_GAP)
        );
        assert_eq!(row_details_left(d, &w, 1, 100.0), None);
    }

    /// With a top hairline (D-227, D-1092), it shows once the rows are
    /// scrolled down, and not at the top.
    #[test]
    fn the_top_hairline_shows_once_scrolled() {
        use crate::kit::WidgetTree;
        let mut view = sample();
        view.set_inset_top(3.0);
        view.set_top_hairline(true);
        view.expand_all();
        let mut tree = WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((220.0, 40.0), 1.0, &mut text);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.hairline_rect(), None, "at the top");
        v.scroll_by(10.0);
        let line = v.hairline_rect().expect("scrolled");
        assert_eq!(line.h, 1.0);
        assert_eq!(line.y, v.rows_rect().y + 3.0);
    }

    /// Rows wider than the view scroll sideways (D-227): the content's
    /// width comes from the rows drawn, a sideways scroll stops at its
    /// edge, the bar wakes on a resize (not the first draw), and a wider
    /// view brings it back in range.
    #[test]
    fn rows_wider_than_the_view_scroll_sideways() {
        use crate::kit::WidgetTree;
        let mut tree = WidgetTree::new();
        let id = tree.add(sample());
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        let mut frame = |t: &mut WidgetTree, w: f32| {
            t.layout((w, 200.0), 1.0, &mut text);
            scene.clear(1.0);
            t.invalidate_all();
            t.paint(&mut scene, &mut text);
        };
        frame(&mut tree, 60.0);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert!(v.content_w > 60.0, "the rows are wider: {}", v.content_w);
        assert!(v.h_bar_row().is_none(), "no bar on the first draw");
        // Whole device px (scale 1 here).
        let max = v.max_scroll_x().round();
        tree.scroll((30.0, 50.0), 1000.0, 0.0, true);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.scroll_x, max, "stops at the edge");
        assert!(v.h_bar_row().is_some(), "the bar shows while it scrolls");
        tree.scroll((30.0, 50.0), -7.0, 0.0, true);
        assert_eq!(
            tree.get_mut_quiet::<TreeView>(id).unwrap().scroll_x,
            max - 7.0
        );
        // Narrower: the bar shows; wide enough: back in range.
        frame(&mut tree, 50.0);
        frame(&mut tree, 1000.0);
        assert_eq!(tree.get_mut_quiet::<TreeView>(id).unwrap().scroll_x, 0.0);
    }

    /// Indent guides (D-229): off by default; switching reports a change
    /// once; a row draws one line per ancestor.
    #[test]
    fn indent_guides_draw_a_line_per_ancestor() {
        let mut v = sample();
        v.set_expanded(1, true);
        v.set_expanded(4, true);
        assert!(!v.indent_guides);
        assert!(v.set_indent_guides(true));
        assert!(!v.set_indent_guides(true), "no change the second time");
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(v);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 400.0), 1.0, &mut text);
        let count = |tree: &mut crate::kit::WidgetTree, text: &mut oxide_render::TextSystem| {
            let mut scene = oxide_render::Scene::new(1.0);
            tree.invalidate_all();
            tree.paint(&mut scene, text);
            scene.quad_count()
        };
        let with = count(&mut tree, &mut text);
        tree.get_mut_quiet::<TreeView>(id)
            .unwrap()
            .set_indent_guides(false);
        let without = count(&mut tree, &mut text);
        // Depths of the seven rows: 0, 1, 2, 2, 1, 2, 1 → 9 lines.
        let depths: usize = {
            let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
            v.rows
                .iter()
                .map(|&r| v.tree.nodes[r as usize].depth as usize)
                .sum()
        };
        assert_eq!(with - without, depths);
    }

    /// A row clipped by the view's edge shows in full as the mouse comes
    /// over it (D-230, D-239), rounded as the highlight; the overlay lets
    /// the mouse through to the row, and a scroll or a row that fits
    /// closes it.
    #[test]
    fn a_clipped_row_shows_in_full_after_a_rest() {
        use crate::kit::{Widget, WidgetTree};
        let mut tree = WidgetTree::new();
        let id = tree.add(sample().expanding());
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((70.0, 200.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        // Row 0, the root: its name and path are wider than 70 px.
        let at = (30.0, row_height() / 2.0);
        let e = tree
            .get_mut_quiet::<TreeView>(id)
            .unwrap()
            .expansion(at)
            .expect("clipped");
        assert!(e.rect.x + e.rect.w > 70.0, "past the edge: {:?}", e.rect);
        assert_eq!(e.rect.h, row_height() - 2.0, "the highlight's box");
        assert_eq!(e.radius, 4.0);
        assert_eq!(e.border.map(|b| b.0), None, "the selection: no outline");
        tree.mouse_moved(at);
        tree.update(0.0);
        assert!(tree.showing_expansion(), "at once (D-239)");
        tree.layout((70.0, 200.0), 1.0, &mut text);
        assert_eq!(
            tree.hit_test(at),
            Some(id),
            "the mouse goes through to the row"
        );
        tree.mouse_moved((32.0, row_height() / 2.0));
        assert!(tree.showing_expansion(), "moving within the row keeps it");
        tree.scroll(at, 0.0, 5.0, true);
        assert!(!tree.showing_expansion(), "a scroll closes it");
        // Wide enough: nothing to show.
        tree.layout((600.0, 200.0), 1.0, &mut text);
        tree.paint(&mut scene, &mut text);
        assert!(
            tree.get_mut_quiet::<TreeView>(id)
                .unwrap()
                .expansion(at)
                .is_none()
        );
    }

    /// A node by its path (D-241: Select Opened File).
    #[test]
    fn a_node_is_found_by_its_path() {
        let v = sample();
        let t = &v.tree;
        for id in 1..t.nodes.len() as u32 {
            let path = t.root.join(t.path(id));
            assert_eq!(t.find(&path), Some(id), "{path:?}");
        }
        assert_eq!(t.find(&t.root.join("nope")), None);
        assert_eq!(t.find(Path::new("/elsewhere/x")), None);
    }

    /// A right-click selects the row and asks for its menu with its file
    /// (D-244).
    #[test]
    fn a_right_click_asks_for_the_rows_menu() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let asked = Rc::new(RefCell::new(Vec::new()));
        let a = asked.clone();
        let view = sample().on_menu(move |_, path, at| a.borrow_mut().push((path, at)));
        let root = view.tree.root.clone();
        let want = root.join(view.tree.path(view.rows[2]));
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 300.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let p = (40.0, 2.5 * row_height());
        tree.mouse_down(p, winit::event::MouseButton::Right, 1);
        assert_eq!(*asked.borrow(), [(want, p)]);
        assert_eq!(tree.get_mut_quiet::<TreeView>(id).unwrap().selected, 2);
    }

    /// `on_select` hears selections made by input, a click or keys, with
    /// the node; not ones made through code (D-433).
    #[test]
    fn input_that_selects_a_row_says_so() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let heard = Rc::new(RefCell::new(Vec::new()));
        let h = heard.clone();
        let mut view = sample().on_select(move |_, node| h.borrow_mut().push(node));
        view.select(1);
        let second = view.rows[2];
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        tree.set_focus(Some(id));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 300.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        assert!(heard.borrow().is_empty(), "not for `select`");
        tree.mouse_down(
            (40.0, 2.5 * row_height()),
            winit::event::MouseButton::Left,
            1,
        );
        tree.mouse_up((40.0, 2.5 * row_height()), winit::event::MouseButton::Left);
        tree.perform_action(&crate::kit::actions::MOVE_DOWN);
        let now = tree.get_mut_quiet::<TreeView>(id).unwrap().selected_node();
        assert_ne!(now, second);
        assert_eq!(*heard.borrow(), [second, now]);
        // A click on the selected row changes nothing.
        tree.mouse_down(
            (40.0, 3.5 * row_height()),
            winit::event::MouseButton::Left,
            1,
        );
        assert_eq!(heard.borrow().len(), 2);
    }

    /// Dragging a row onto a folder (D-248): nothing until the mouse has
    /// moved a little; a file's row stands for its folder; not into
    /// itself, nor where it already is; the drop reports file and folder.
    #[test]
    fn a_row_dragged_onto_a_folder_is_dropped_there() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let dropped = Rc::new(RefCell::new(Vec::new()));
        let d = dropped.clone();
        let mut view = sample().on_drop(move |_, from, to| d.borrow_mut().push((from, to)));
        // `a` open: rows root, a, a/x.rs, a/y.rs, b, f.rs.
        let a = view.rows.iter().position(|&n| n == 1).unwrap();
        view.set_expanded(a, true);
        let row_of = |v: &TreeView, node: u32| v.rows.iter().position(|&n| n == node).unwrap();
        let (a, x, b, f) = (
            row_of(&view, 1),
            row_of(&view, 4),
            row_of(&view, 2),
            row_of(&view, 3),
        );
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let drag = |tree: &mut crate::kit::WidgetTree, from: usize, to: usize, by: f32| {
            let (fy, ty) = (tree_row_y(tree, id, from), tree_row_y(tree, id, to));
            tree.mouse_down((40.0, fy), winit::event::MouseButton::Left, 1);
            let end = if from == to {
                (40.0 + by, fy)
            } else {
                (40.0, ty)
            };
            tree.mouse_moved(end);
            tree.mouse_up(end, winit::event::MouseButton::Left);
        };
        drag(&mut tree, f, f, 2.0);
        assert!(dropped.borrow().is_empty(), "too small a move");
        // f.rs onto b; then onto a's file x.rs: into a.
        drag(&mut tree, f, b, 0.0);
        drag(&mut tree, f, x, 0.0);
        let root = PathBuf::from("root");
        assert_eq!(
            *dropped.borrow(),
            [
                (vec![root.join("f.rs")], root.join("b")),
                (vec![root.join("f.rs")], root.join("a")),
            ]
        );
        dropped.borrow_mut().clear();
        // a onto its own file: not into itself; x.rs onto a: already there.
        drag(&mut tree, a, x, 0.0);
        drag(&mut tree, x, a, 0.0);
        assert!(dropped.borrow().is_empty());
    }

    /// Files from other apps (D-1797977211): the folder under them shows,
    /// a file's row standing for its folder and the space below for the
    /// root; let go, they're reported with it, and OxIDE's own come back
    /// are a move. A closed folder rested on opens; not into themselves.
    #[test]
    fn files_from_other_apps_drop_on_folders() {
        use crate::kit::FileDrag;
        use std::cell::RefCell;
        use std::rc::Rc;
        let (copied, moved) = (Rc::new(RefCell::new(vec![])), Rc::new(RefCell::new(vec![])));
        let (c, m) = (copied.clone(), moved.clone());
        let mut view = sample()
            .on_drop(move |_, from, to| m.borrow_mut().push((from, to)))
            .on_files(move |_, from, to| c.borrow_mut().push((from, to)));
        let a = view.rows.iter().position(|&n| n == 1).unwrap();
        view.set_expanded(a, true);
        let row_of = |v: &TreeView, node: u32| v.rows.iter().position(|&n| n == node).unwrap();
        let (x, b) = (row_of(&view, 4), row_of(&view, 2));
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let root = PathBuf::from("root");
        let drag = |own, files: &[&str]| {
            let files = files.iter().map(PathBuf::from).collect();
            Rc::new(FileDrag { files, own })
        };
        let target = |tree: &mut crate::kit::WidgetTree| {
            let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
            v.files_over.as_ref().and_then(|o| o.target)
        };
        let (on_x, on_b) = (
            (40.0, tree_row_y(&mut tree, id, x)),
            (40.0, tree_row_y(&mut tree, id, b)),
        );
        let below = (40.0, 500.0);
        let theirs = drag(false, &["/tmp/new.txt"]);
        for (at, node) in [(on_x, 1), (on_b, 2), (below, 0)] {
            assert!(tree.files_over(Some(at), &theirs));
            assert_eq!(target(&mut tree), Some(node));
            assert!(tree.has_damage(), "it shows");
            tree.paint(&mut scene, &mut text);
        }
        tree.files_over(None, &theirs);
        assert_eq!(target(&mut tree), None);
        assert!(tree.has_damage(), "and goes");
        tree.files_dropped(on_x, &theirs);
        tree.files_dropped(below, &theirs);
        let new = vec![PathBuf::from("/tmp/new.txt")];
        assert_eq!(
            *copied.borrow(),
            [(new.clone(), root.join("a")), (new, root.clone())]
        );
        assert!(moved.borrow().is_empty());
        // Our own, out and back: moved, less what's there already.
        tree.files_dropped(on_x, &drag(true, &["root/a/y.rs", "root/f.rs"]));
        assert_eq!(*moved.borrow(), [(vec![root.join("f.rs")], root.join("a"))]);
        // A folder onto a file in it; a file onto its own folder.
        tree.files_dropped(on_x, &drag(true, &["root/a"]));
        tree.files_dropped(on_x, &drag(true, &["root/a/y.rs"]));
        assert_eq!((moved.borrow().len(), copied.borrow().len()), (1, 2));
        // Rested on, a closed folder opens.
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        v.set_expanded(a, false);
        // f.rs, below it, selected.
        v.select_node(3);
        let on_a = (40.0, tree_row_y(&mut tree, id, a));
        tree.files_over(Some(on_a), &theirs);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert!(!v.is_expanded(a), "not at once");
        v.files_over.as_mut().unwrap().since -= crate::theme::motion::DRAG_OPEN_DELAY;
        tree.files_over(Some(on_a), &theirs);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert!(v.is_expanded(a));
        assert_eq!(v.selected_node(), 3, "still selected");
    }

    /// A drag the system takes over (D-1797977211): its files are known
    /// once it's moving, and the view lets go of it without a drop.
    #[test]
    fn a_drag_the_system_takes_ends_without_a_drop() {
        use std::cell::Cell;
        use std::rc::Rc;
        let drops = Rc::new(Cell::new(0));
        let d = drops.clone();
        let view = sample().on_drop(move |_, _, _| d.set(d.get() + 1));
        let row = |n: u32| view.rows.iter().position(|&r| r == n).unwrap();
        let (b, f) = (row(2), row(3));
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 600.0), 1.0, &mut text);
        let (by, fy) = (tree_row_y(&mut tree, id, b), tree_row_y(&mut tree, id, f));
        let left = winit::event::MouseButton::Left;
        tree.mouse_down((40.0, fy), left, 1);
        assert_eq!(tree.dragged_files, None, "only pressed");
        assert!(tree.overlays().is_empty());
        tree.mouse_moved((40.0, by));
        assert_eq!(tree.overlays().len(), 1, "its picture shows");
        assert_eq!(tree.dragged_files, Some(vec![PathBuf::from("root/f.rs")]));
        tree.drag_taken();
        assert!(tree.overlays().is_empty(), "the system's drag has its own");
        tree.mouse_moved((40.0, by));
        tree.mouse_up((40.0, by), left);
        assert_eq!((drops.get(), &tree.dragged_files), (0, &None));
    }

    /// A drag's picture (D-1798062471) names what it carries, follows the
    /// pointer without being under it, and goes when it's let go.
    #[test]
    fn a_drags_picture_follows_the_pointer() {
        let mut view = sample().on_drop(|_, _, _| {}).multi_select();
        let row = |v: &TreeView, n: u32| v.rows.iter().position(|&r| r == n).unwrap();
        let (b, f) = (row(&view, 2), row(&view, 3));
        view.select_node(3);
        view.extra = vec![2];
        let one = view.picture_of(1);
        assert_eq!((one.rows.len(), one.rows[0].1.as_str()), (1, "a"));
        let names: Vec<_> = view.picture_of(3).rows.into_iter().map(|r| r.1).collect();
        assert_eq!(names, ["b", "f.rs"], "the selected rows, as listed");
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 600.0), 1.0, &mut text);
        let (by, fy) = (tree_row_y(&mut tree, id, b), tree_row_y(&mut tree, id, f));
        let left = winit::event::MouseButton::Left;
        tree.mouse_down((40.0, fy), left, 1);
        tree.mouse_moved((40.0, fy + 2.0));
        assert!(tree.overlays().is_empty(), "too small a move");
        for at in [(40.0, by), (60.0, 300.0)] {
            tree.mouse_moved(at);
            tree.layout((300.0, 600.0), 1.0, &mut text);
            let picture = tree.overlays()[0];
            let frame = tree.frame(picture);
            let want = drag_picture_at(at);
            assert_eq!((frame.x, frame.y), (want.x, want.y));
            assert_eq!(frame.h, 2.0 * row_height());
        }
        tree.mouse_up((60.0, 300.0), left);
        assert!(tree.overlays().is_empty());
    }

    /// A tree without drags (Agent Sessions): a plain click on one of
    /// several selected rows leaves it alone at once, ⌫ goes to the owner
    /// with the selection kept (in speed search it edits the text), a
    /// search selects its match alone, and an owner can put a selection
    /// back.
    #[test]
    fn rows_select_together_and_delete_without_drags() {
        use crate::kit::actions::{DELETE_BACKWARD, DELETE_FORWARD, MOVE_DOWN_SEL};
        let deletes = std::rc::Rc::new(std::cell::Cell::new(0));
        let d = deletes.clone();
        let view = sample()
            .multi_select()
            .on_menu(|_, _, _| {})
            .on_delete(move |_| d.set(d.get() + 1));
        let row = |n: u32| view.rows.iter().position(|&r| r == n).unwrap();
        let (a, f) = (row(1), row(3));
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 600.0), 1.0, &mut text);
        let click = |tree: &mut crate::kit::WidgetTree, row, m| {
            tree.modifiers = m;
            let p = (150.0, tree_row_y(tree, id, row));
            tree.mouse_down(p, winit::event::MouseButton::Left, 1);
            tree.mouse_up(p, winit::event::MouseButton::Left);
            tree.modifiers = Default::default();
        };
        use winit::keyboard::ModifiersState as M;
        click(&mut tree, a, M::empty());
        click(&mut tree, f, M::SHIFT);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.selected_rows(), [1, 2, 3]);
        for key in [DELETE_BACKWARD, DELETE_FORWARD] {
            assert!(tree.perform_action(&key).is_some());
        }
        assert_eq!(deletes.get(), 2);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.selected_rows(), [1, 2, 3], "kept");
        let was = v.row_selection();
        // A right-click on one of them: the menu is for them all still.
        let p = (150.0, tree_row_y(&mut tree, id, a));
        tree.mouse_down(p, winit::event::MouseButton::Right, 1);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!((v.selected_node(), v.selected_rows()), (1, vec![1, 2, 3]));
        assert_eq!((was.main, was.others.as_slice()), (3, &[1, 2][..]));
        let b = row_of_in(&mut tree, id, 2);
        click(&mut tree, b, M::empty());
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.selected_rows(), [2], "the row clicked alone");
        v.set_row_selection(was.clone());
        assert_eq!(v.row_selection(), was);
        // Speed search: ⌫ is its own, and its match is selected alone.
        v.search = Some(TextInput::default());
        v.search.as_mut().unwrap().text = "b".into();
        v.search_edited();
        assert_eq!(v.selected_rows(), [2]);
        tree.perform_action(&DELETE_BACKWARD);
        assert_eq!(deletes.get(), 2);
        tree.get_mut_quiet::<TreeView>(id).unwrap().search = None;
        tree.perform_action(&MOVE_DOWN_SEL);
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.selected_rows(), [2, 3]);
    }

    /// Several rows (D-251): ⌘-click adds and removes, ⇧-click and ⇧↓
    /// select a range, a plain click on a selected row leaves it alone on
    /// release but drags them all; a folder's selected children go with it.
    #[test]
    fn rows_select_together_and_drag_together() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let dropped = Rc::new(RefCell::new(Vec::new()));
        let d = dropped.clone();
        let mut view = sample()
            .multi_select()
            .on_drop(move |_, from, to| d.borrow_mut().push((from, to)));
        let a = view.rows.iter().position(|&n| n == 1).unwrap();
        view.set_expanded(a, true);
        // Rows: root, a, a/x.rs, a/y.rs, b, f.rs.
        let row_of = |v: &TreeView, node: u32| v.rows.iter().position(|&n| n == node).unwrap();
        let (x, y, b, f) = (
            row_of(&view, 4),
            row_of(&view, 5),
            row_of(&view, 2),
            row_of(&view, 3),
        );
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((300.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let click =
            |tree: &mut crate::kit::WidgetTree, row: usize, m: winit::keyboard::ModifiersState| {
                tree.modifiers = m;
                // On the label, clear of a folder's chevron.
                let p = (150.0, tree_row_y(tree, id, row));
                tree.mouse_down(p, winit::event::MouseButton::Left, 1);
                tree.mouse_up(p, winit::event::MouseButton::Left);
                tree.modifiers = winit::keyboard::ModifiersState::empty();
            };
        let paths = |tree: &mut crate::kit::WidgetTree| {
            tree.get_mut_quiet::<TreeView>(id)
                .unwrap()
                .selected_paths()
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
        };
        use winit::keyboard::ModifiersState as M;
        click(&mut tree, x, M::empty());
        click(&mut tree, f, M::SUPER);
        assert_eq!(paths(&mut tree), ["root/a/x.rs", "root/f.rs"]);
        click(&mut tree, x, M::SUPER);
        assert_eq!(paths(&mut tree), ["root/f.rs"], "⌘-click again removes");
        // ⇧ selects from the row last clicked.
        click(&mut tree, f, M::empty());
        click(&mut tree, y, M::SHIFT);
        assert_eq!(paths(&mut tree), ["root/a/y.rs", "root/b", "root/f.rs"]);
        tree.perform_action(&crate::kit::actions::MOVE_UP_SEL);
        assert_eq!(
            paths(&mut tree),
            ["root/a/x.rs", "root/a/y.rs", "root/b", "root/f.rs"]
        );
        // A folder and its child: the child goes with the folder.
        let a_row = row_of_in(&mut tree, id, 1);
        click(&mut tree, a_row, M::empty());
        click(&mut tree, x, M::SUPER);
        assert_eq!(paths(&mut tree), ["root/a"]);
        // x.rs and y.rs dragged together onto b.
        click(&mut tree, x, M::empty());
        click(&mut tree, y, M::SUPER);
        let (yy, by) = (tree_row_y(&mut tree, id, y), tree_row_y(&mut tree, id, b));
        tree.mouse_down((40.0, yy), winit::event::MouseButton::Left, 1);
        tree.mouse_moved((40.0, by));
        tree.mouse_up((40.0, by), winit::event::MouseButton::Left);
        let root = PathBuf::from("root");
        assert_eq!(
            *dropped.borrow(),
            [(
                vec![root.join("a/x.rs"), root.join("a/y.rs")],
                root.join("b")
            )]
        );
        // Dragged by the row that isn't the last one selected: both still.
        dropped.borrow_mut().clear();
        let xy = tree_row_y(&mut tree, id, x);
        tree.mouse_down((40.0, xy), winit::event::MouseButton::Left, 1);
        assert_eq!(paths(&mut tree), ["root/a/x.rs", "root/a/y.rs"]);
        tree.mouse_moved((40.0, by));
        tree.mouse_up((40.0, by), winit::event::MouseButton::Left);
        assert_eq!(
            *dropped.borrow(),
            [(
                vec![root.join("a/x.rs"), root.join("a/y.rs")],
                root.join("b")
            )]
        );
        // A plain click on a selected row: just it, after release.
        click(&mut tree, y, M::empty());
        assert_eq!(paths(&mut tree), ["root/a/y.rs"]);
    }

    fn row_of_in(tree: &mut crate::kit::WidgetTree, id: crate::kit::WidgetId, node: u32) -> usize {
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        v.rows.iter().position(|&n| n == node).unwrap()
    }

    /// The vertical centre of `row` in window px.
    fn tree_row_y(tree: &mut crate::kit::WidgetTree, id: crate::kit::WidgetId, row: usize) -> f32 {
        let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
        let r = v.row_rect(row);
        r.y + r.h / 2.0
    }

    #[test]
    fn expand_and_collapse_splice_rows() {
        let mut v = sample();
        assert_eq!(v.rows, vec![0, 1, 2, 3]);
        v.set_expanded(1, true);
        assert_eq!(v.rows, vec![0, 1, 4, 5, 2, 3]);
        v.set_expanded(4, true); // "b" is now row 4
        assert_eq!(v.rows, vec![0, 1, 4, 5, 2, 6, 3]);
        v.select(6); // f.rs
        v.set_expanded(1, false);
        assert_eq!(v.rows, vec![0, 1, 2, 6, 3]);
        assert_eq!(v.selected_node(), 3, "selection follows its node");
        // Re-expanding restores "a"'s children only.
        v.set_expanded(1, true);
        assert_eq!(v.rows, vec![0, 1, 4, 5, 2, 6, 3]);
    }

    #[test]
    fn enter_on_a_file_opens_it_and_on_a_folder_expands() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let root = std::env::temp_dir().join(format!("oxide-tree-open-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        let opened = Rc::new(RefCell::new(Vec::new()));
        let o = opened.clone();
        let view = TreeView::new(FileTree::scan(&root).unwrap())
            .on_open(move |_, p| o.borrow_mut().push(p));
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        tree.set_focus(Some(id));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        // Row 0 is the root (expanded), row 1 is `src` (collapsed).
        tree.perform_action(&crate::kit::actions::MOVE_DOWN);
        tree.perform_action(&crate::kit::actions::INSERT_NEWLINE);
        assert!(opened.borrow().is_empty(), "a folder expands, doesn't open");
        tree.perform_action(&crate::kit::actions::MOVE_DOWN);
        tree.perform_action(&crate::kit::actions::INSERT_NEWLINE);
        assert_eq!(*opened.borrow(), [root.join("src/main.rs")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Previewing (D-587): a file clicked once, or Space on it, goes to
    /// `on_preview` (Space saying so); a folder doesn't; a double-click
    /// opens.
    #[test]
    fn a_click_or_space_previews_a_file() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let root = std::env::temp_dir().join(format!("oxide-tree-preview-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("a.rs"), "").unwrap();
        let previewed = Rc::new(RefCell::new(Vec::new()));
        let opened = Rc::new(RefCell::new(Vec::new()));
        let (p, o) = (previewed.clone(), opened.clone());
        let view = TreeView::new(FileTree::scan(&root).unwrap())
            .on_preview(move |_, path, space| p.borrow_mut().push((path, space)))
            .on_open(move |_, path| o.borrow_mut().push(path));
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        tree.set_focus(Some(id));
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        // Rows: the root, `src`, `a.rs`.
        let row = |tree: &mut crate::kit::WidgetTree, r: usize| {
            let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
            let rect = v.row_rect(r);
            (rect.x + 60.0, rect.y + rect.h / 2.0)
        };
        let src = row(&mut tree, 1);
        tree.mouse_down(src, winit::event::MouseButton::Left, 1);
        tree.mouse_up(src, winit::event::MouseButton::Left);
        assert!(previewed.borrow().is_empty(), "a folder isn't previewed");
        let file = row(&mut tree, 2);
        tree.mouse_down(file, winit::event::MouseButton::Left, 1);
        tree.mouse_up(file, winit::event::MouseButton::Left);
        assert_eq!(*previewed.borrow(), [(root.join("a.rs"), false)]);
        tree.key_event(&Event::Ime(winit::event::Ime::Commit(" ".into())));
        assert_eq!(previewed.borrow()[1], (root.join("a.rs"), true));
        tree.mouse_down(file, winit::event::MouseButton::Left, 2);
        tree.mouse_up(file, winit::event::MouseButton::Left);
        assert_eq!(*opened.borrow(), [root.join("a.rs")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Open Directories with Single Click (D-730): a plain click opens and
    /// closes a folder (on release, so a dragged folder isn't), the
    /// double-click's second click doesn't undo it; off, a click only
    /// selects.
    #[test]
    fn a_single_click_opens_a_folder_when_asked() {
        let root = std::env::temp_dir().join(format!("oxide-tree-single-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "").unwrap();
        let view = TreeView::new(FileTree::scan(&root).unwrap()).on_drop(|_, _, _| {});
        let mut tree = crate::kit::WidgetTree::new();
        let id = tree.add(view);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 1.0, &mut text);
        let at = |tree: &mut crate::kit::WidgetTree| {
            let v = tree.get_mut_quiet::<TreeView>(id).unwrap();
            let rect = v.row_rect(1);
            (rect.x + 80.0, rect.y + rect.h / 2.0)
        };
        let rows = |tree: &mut crate::kit::WidgetTree| {
            tree.get_mut_quiet::<TreeView>(id).unwrap().row_count()
        };
        let src = at(&mut tree);
        tree.mouse_down(src, winit::event::MouseButton::Left, 1);
        tree.mouse_up(src, winit::event::MouseButton::Left);
        assert_eq!(rows(&mut tree), 2, "off: selected, still closed");
        tree.get_mut::<TreeView>(id)
            .unwrap()
            .set_single_click_dirs(true);
        tree.mouse_down(src, winit::event::MouseButton::Left, 1);
        tree.mouse_up(src, winit::event::MouseButton::Left);
        assert_eq!(rows(&mut tree), 3, "opened");
        tree.mouse_down(src, winit::event::MouseButton::Left, 2);
        tree.mouse_up(src, winit::event::MouseButton::Left);
        assert_eq!(
            rows(&mut tree),
            3,
            "a double-click's second click leaves it"
        );
        tree.mouse_down(src, winit::event::MouseButton::Left, 1);
        tree.mouse_up(src, winit::event::MouseButton::Left);
        assert_eq!(rows(&mut tree), 2, "closed");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Ignored names (D-732) leave files and folders out of a scan and of
    /// a tree already read; a scope's view (D-735) keeps only its files
    /// and the folders holding them.
    #[test]
    fn trees_lose_ignored_names_and_keep_a_scopes_files() {
        assert!(name_glob("*.pyc", "a.pyc") && name_glob("vssver?.scc", "vssver2.scc"));
        assert!(!name_glob("*.pyc", "a.py"));
        let v = sample();
        let pruned = v.tree.pruned(&|n, _| n == "a" || n == "z.rs");
        let names: Vec<&str> = pruned.nodes.iter().map(|n| &*n.name).collect();
        assert_eq!(names, ["root", "b", "f.rs"]);
        assert_eq!(pruned.nodes[0].children, [1, 2]);
        let kept = v.tree.keeping(&|rel| rel == "a/y.rs");
        let paths: Vec<String> = (1..kept.nodes.len() as u32).map(|n| kept.path(n)).collect();
        assert_eq!(paths, ["a", "a/y.rs"]);
        let root = std::env::temp_dir().join(format!("oxide-tree-ignored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("__pycache__")).unwrap();
        std::fs::write(root.join("keep.txt"), "").unwrap();
        std::fs::write(root.join("x.pyc"), "").unwrap();
        let rules = ScanRules {
            ignored: vec!["*.pyc".into(), "__pycache__".into()],
            ..Default::default()
        };
        let t = FileTree::scan_rules(&root, &rules).unwrap();
        let names: Vec<&str> = t.nodes.iter().skip(1).map(|n| &*n.name).collect();
        assert_eq!(names, ["keep.txt"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Problem marks and badges (D-731, D-733) say whether they changed.
    #[test]
    fn problem_marks_and_badges_report_changes() {
        let mut v = sample();
        let set: std::collections::HashSet<String> = ["a".to_string(), "a/x.rs".into()].into();
        assert!(v.set_problems(set.clone()));
        assert!(!v.set_problems(set));
        assert!(v.has_problem("a/x.rs") && !v.has_problem("b"));
        let badge = |icon: &oxide_render::Icon, text: &str| Badge {
            icon: icon.clone(),
            text: text.into(),
        };
        let both = vec![
            badge(crate::icons::bookmark(), ""),
            badge(crate::icons::lock_other(), "Locked by Ann"),
        ];
        let badges: HashMap<String, Vec<Badge>> = [("f.rs".to_string(), both)].into();
        assert!(v.set_badges(badges.clone()));
        assert!(!v.set_badges(badges));
        // Their words are the row's tooltip; another row has none.
        v.bounds = Rect::new(0.0, 0.0, 200.0, 400.0);
        let rows = v.rows.clone();
        let tip = |name: &str| {
            let row = rows
                .iter()
                .position(|&id| &*v.tree.nodes[id as usize].name == name);
            let y = v.lead() + row_height() * (row.unwrap() as f32 + 0.5);
            Widget::tooltip(&v, (60.0, y))
        };
        assert_eq!(tip("f.rs").as_deref(), Some("Locked by Ann"));
        assert_eq!(tip("a"), None);
    }

    #[test]
    fn a_new_tree_keeps_expanded_folders_and_the_selected_path() {
        let root = std::env::temp_dir().join(format!("oxide-tree-set-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["a", "b"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("a/x.rs"), "").unwrap();
        std::fs::write(root.join("b/z.rs"), "").unwrap();
        let mut v = TreeView::new(FileTree::scan(&root).unwrap());
        v.set_expanded(2, true); // b
        v.select(3); // b/z.rs
        // A file appears in `a` (collapsed) and one in `b` (expanded).
        std::fs::write(root.join("a/w.rs"), "").unwrap();
        std::fs::write(root.join("b/y.rs"), "").unwrap();
        v.set_tree(FileTree::scan(&root).unwrap());
        let names: Vec<&str> = v
            .rows
            .iter()
            .map(|&r| &*v.tree.nodes[r as usize].name)
            .collect();
        assert_eq!(names[1..], ["a", "b", "y.rs", "z.rs"]);
        assert_eq!(v.tree.path(v.selected_node()), "b/z.rs");
        // The selected file goes: the selection stays on its row.
        std::fs::remove_file(root.join("b/z.rs")).unwrap();
        v.set_tree(FileTree::scan(&root).unwrap());
        assert_eq!(v.rows.len(), 4);
        assert_eq!(v.tree.path(v.selected_node()), "b/y.rs");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn collapse_moves_selection_out_of_hidden_rows() {
        let mut v = sample();
        v.set_expanded(1, true);
        v.select(3); // y.rs
        v.set_expanded(1, false);
        assert_eq!(v.selected_node(), 1);
    }

    #[test]
    fn expand_all_lists_everything_in_order() {
        let mut v = sample();
        v.expand_all();
        assert_eq!(v.rows, vec![0, 1, 4, 5, 2, 6, 3]);
        v.collapse_all();
        assert_eq!(v.rows, vec![0, 1, 2, 3]);
    }

    #[test]
    fn matching_prefers_contiguous_then_subsequence() {
        assert_eq!(match_ranges("TreeView.rs", "view"), Some(vec![4..8]));
        assert_eq!(match_ranges("TreeView.rs", "tv"), Some(vec![0..1, 4..5]));
        assert_eq!(match_ranges("TreeView.rs", "trv"), Some(vec![0..2, 4..5]));
        assert_eq!(match_ranges("abc", "abd"), None);
        assert_eq!(match_ranges("Ünïcode", "ün"), Some(vec![0..3]));
        assert_eq!(match_ranges("abc", ""), None);
    }

    /// A row's state (D-1039): told apart from the same again, its words
    /// over its icon (not its name) and as its accessible description.
    #[test]
    fn node_states_show_on_the_icon_with_their_words() {
        use crate::kit::WidgetTree;
        let mut v = sample();
        v.bounds = Rect::new(0.0, 0.0, 200.0, 400.0);
        v.set_expanded(1, true); // rows: root, a, x.rs, y.rs, b, f.rs
        let working = NodeState {
            spinning: true,
            dot: None,
            text: "Working".into(),
        };
        let mut states = vec![None; v.tree.nodes.len()];
        states[1] = Some(working.clone());
        assert!(v.set_node_states(states.clone()), "changed");
        assert!(!v.set_node_states(states), "the same again");
        // The words over the icon, not over the name.
        let node = &v.tree.nodes[1];
        let x = LEFT + v.level(node) * INDENT + v.icon_x() + ICON / 2.0;
        let y = v.lead() + row_height() * 1.5;
        assert_eq!(Widget::tooltip(&v, (x, y)).as_deref(), Some("Working"));
        assert_eq!(Widget::tooltip(&v, (x + 60.0, y)), None, "the name");
        assert_eq!(Widget::tooltip(&v, (x, y + row_height())), None, "no state");
        // Screen readers: the row's description.
        let mut tree = WidgetTree::new();
        let id = tree.add(v);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((200.0, 400.0), 2.0, &mut text);
        let update = tree.accessibility("Test");
        let a = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TreeItem && n.label() == Some("a"))
            .unwrap();
        assert_eq!(a.1.description(), Some("Working"));
    }

    /// The tree's rows are exposed as virtual tree items, with focus and
    /// actions.
    #[test]
    fn accessibility_tree_exposes_rows_focus_and_actions() {
        use crate::kit::WidgetTree;
        let mut v = sample();
        v.bounds = Rect::new(0.0, 0.0, 200.0, 400.0);
        v.set_expanded(1, true); // rows: root, a, x.rs, y.rs, b, f.rs
        v.select(2);
        let mut tree = WidgetTree::new();
        let id = tree.add(v);
        tree.set_root(id);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((200.0, 400.0), 2.0, &mut text);
        tree.set_focus(Some(id));
        let update = tree.accessibility("Test");
        let items: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::TreeItem)
            .collect();
        assert_eq!(items.len(), 6, "every row is near the viewport");
        let a = items.iter().find(|(_, n)| n.label() == Some("a")).unwrap();
        assert_eq!(a.1.level(), Some(2));
        assert_eq!(a.1.is_expanded(), Some(true));
        assert!(a.1.supports_action(AkAction::Collapse));
        // Bounds are physical px: row 1 at one row height, doubled.
        assert_eq!(a.1.bounds().unwrap().y0, (ROW_HEIGHT * 2.0) as f64);
        // Focus is the selected row (x.rs).
        let focused = update
            .nodes
            .iter()
            .find(|(n, _)| *n == update.focus)
            .unwrap();
        assert_eq!(focused.1.label(), Some("x.rs"));
        assert_eq!(focused.1.is_selected(), Some(true));

        // Collapse "a" via an assistive-technology action.
        let req = accesskit::ActionRequest {
            action: AkAction::Collapse,
            target_tree: accesskit::TreeId::ROOT,
            target_node: a.0,
            data: None,
        };
        assert!(tree.accessibility_action(&req));
        assert_eq!(
            tree.get_mut_quiet::<TreeView>(id).unwrap().rows,
            vec![0, 1, 2, 3]
        );
    }

    #[test]
    fn fast_query_agrees_with_match_ranges() {
        let names = [
            "TreeView.rs",
            "mod.rs",
            "Ünïcode",
            "abc",
            "README.md",
            "a.b.c",
        ];
        let queries = [
            "view", "tv", "trv", "rs", "ün", "abd", "md", "...", "x", "Mod",
        ];
        for n in names {
            for q in queries {
                assert_eq!(
                    Query::new(q).matches(n),
                    match_ranges(n, q).is_some(),
                    "{n:?} / {q:?}"
                );
            }
        }
    }

    #[test]
    fn search_finds_next_match_and_wraps() {
        let mut v = sample();
        v.expand_all();
        v.bounds = Rect::new(0.0, 0.0, 200.0, 400.0);
        v.search = Some(TextInput {
            text: ".rs".into(),
            caret: 3,
            ..Default::default()
        });
        v.search_edited();
        assert_eq!(v.selected_node(), 4); // x.rs
        assert_eq!(v.find_match(v.selected, true, false), Some(3)); // y.rs
        assert_eq!(v.find_match(6, true, false), Some(2)); // wraps to x.rs
        assert_eq!(v.find_match(2, false, false), Some(6)); // backwards wraps to f.rs
    }

    /// Speed search in closed folders (issue #39, D-1797036983): a tree that
    /// searches them finds a file whose folder is closed and opens the
    /// folders above it; Up/Down go on through closed folders, in the
    /// order the rows would show; one that doesn't stays with the rows.
    #[test]
    fn search_finds_files_in_closed_folders() {
        let search = |v: &mut TreeView, q: &str| {
            v.bounds = Rect::new(0.0, 0.0, 200.0, 400.0);
            v.search = Some(TextInput {
                text: q.into(),
                caret: q.len(),
                ..Default::default()
            });
            v.search_edited();
        };
        // Rows: root, a, b, f.rs; x.rs, y.rs and z.rs are in closed folders.
        let mut v = sample();
        assert_eq!(v.row_count(), 4);
        search(&mut v, "z.rs");
        assert!(!v.search_matched, "only the rows shown");
        assert_eq!(v.row_count(), 4);

        let mut v = sample().search_collapsed();
        search(&mut v, "z.rs");
        assert!(v.search_matched);
        assert_eq!(v.selected_node(), 6);
        assert!(v.is_expanded(v.rows.iter().position(|&r| r == 2).unwrap()));
        assert!(v.search_opened, "the whole view repaints");
        // a stays closed: only z.rs's folders opened.
        assert_eq!(v.rows, vec![0, 1, 2, 6, 3]);

        // Up/Down: the next match in tree order, opening a on the way.
        let mut v = sample().search_collapsed();
        search(&mut v, ".rs");
        assert_eq!(v.selected_node(), 4, "x.rs, the first in tree order");
        v.next_match(true);
        assert_eq!(v.selected_node(), 5); // y.rs
        v.next_match(true);
        assert_eq!(v.selected_node(), 6); // z.rs, b opened
        v.next_match(true);
        assert_eq!(v.selected_node(), 3); // f.rs
        v.next_match(true);
        assert_eq!(v.selected_node(), 4, "wraps");
        v.next_match(false);
        assert_eq!(v.selected_node(), 3, "backwards");
        assert_eq!(v.rows, vec![0, 1, 4, 5, 2, 6, 3]);
    }

    /// Down to a match in a closed folder opens it and repaints the
    /// whole view, as the rows below it moved (D-1797036983); Down to one
    /// already shown repaints only part of it.
    #[test]
    fn search_opening_folders_repaints_everything() {
        use crate::kit::WidgetTree;
        use oxide_render::{Scene, TextSystem};
        let mut text = TextSystem::new();
        let mut scene = Scene::new(1.0);
        let mut view = sample().search_collapsed();
        view.search = Some(TextInput {
            text: "rs".into(),
            caret: 2,
            ..Default::default()
        });
        view.search_edited();
        let mut t = WidgetTree::new();
        let id = t.add(view);
        t.set_root(id);
        t.layout((300.0, 300.0), 1.0, &mut text);
        t.set_focus(Some(id));
        t.paint(&mut scene, &mut text);
        // x.rs and y.rs: a is open now, b isn't.
        t.perform_action(&crate::kit::actions::MOVE_DOWN);
        assert_eq!(t.get_mut_quiet::<TreeView>(id).unwrap().selected_node(), 5);
        let part = t.paint(&mut scene, &mut text);
        let frame = t.frame(id);
        assert!(
            part.is_some_and(|rects| rects.iter().all(|r| r.h < frame.h)),
            "y.rs was shown: its rows repaint, not the view"
        );
        // z.rs, in closed b.
        t.perform_action(&crate::kit::actions::MOVE_DOWN);
        let v = t.get_mut_quiet::<TreeView>(id).unwrap();
        assert_eq!(v.selected_node(), 6);
        assert!(!v.search_opened, "taken when the damage was worked out");
        let frame = t.frame(id);
        let whole = t.paint(&mut scene, &mut text).is_none_or(|rects| {
            rects.iter().any(|r| {
                r.x <= frame.x
                    && r.y <= frame.y
                    && r.x + r.w >= frame.x + frame.w
                    && r.y + r.h >= frame.y + frame.h
            })
        });
        assert!(whole, "the whole view repaints");
    }

    /// Owner-filled nodes (D-596): expanding an unloaded one reports it
    /// rather than reading the disk, and the owner's tree keeps what's
    /// open and selected by id, though names repeat.
    #[test]
    fn owner_loads_reports_expansions_and_keeps_ids() {
        let n = |name: &str, parent: u32, children: Vec<u32>, depth: u16, unloaded: bool| Node {
            name: name.into(),
            parent,
            children,
            is_dir: true,
            depth,
            kind: None,
            unloaded,
            member: None,
            nested: false,
        };
        let first = FileTree {
            root: PathBuf::new(),
            nodes: vec![
                n("f", 0, vec![1, 2], 0, false),
                n("new", 0, vec![], 1, true),
                n("new", 0, vec![], 1, true),
            ],
            mounts: Vec::new(),
        };
        let mut v = TreeView::new(first.clone()).owner_loads();
        assert_eq!(v.row_count(), 3);
        v.set_expanded(2, true);
        v.set_expanded(2, false);
        v.set_expanded(2, true);
        assert_eq!(v.take_loads(), [2], "once, and nothing read");
        assert!(v.take_loads().is_empty());
        assert_eq!(v.row_count(), 3, "open and empty");
        v.select(2);
        let mut second = first;
        second.nodes[2].unloaded = false;
        second.nodes[2].children = vec![3];
        second.nodes.push(Node {
            is_dir: false,
            ..n("main", 2, vec![], 2, false)
        });
        v.set_tree(second);
        assert_eq!(v.row_count(), 4, "the second `new` open, the first not");
        assert_eq!(v.node_at(3), 3);
        assert_eq!(v.selected_node(), 2);
    }

    /// The Project view's appearance (S22): Sort By, Folders Always on
    /// Top, Show Excluded Files, File Nesting and Show Members.
    #[test]
    fn sorting_nesting_hiding_and_members() {
        let root = std::env::temp_dir().join(format!("oxide-tree-s22-{}", line!()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["b_dir", "target", "z_dir"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for f in [
            "pkg.json", "pkg.lock", "a.ts", "a.js", "a.js.map", "c.md", "B.rs",
        ] {
            std::fs::write(root.join(f), "x").unwrap();
        }
        let names = |t: &FileTree, id: u32| -> Vec<String> {
            t.nodes[id as usize]
                .children
                .iter()
                .map(|&c| t.nodes[c as usize].name.to_string())
                .collect()
        };
        let mut rules = ScanRules {
            excluded: vec!["target".into()],
            ..Default::default()
        };
        let t = FileTree::scan_rules(&root, &rules).unwrap();
        assert_eq!(
            names(&t, 0),
            [
                "b_dir", "target", "z_dir", "a.js", "a.js.map", "a.ts", "B.rs", "c.md", "pkg.json",
                "pkg.lock"
            ]
        );
        // By type, folders mixed in.
        rules.sort = SortBy::Type;
        rules.folders_mixed = true;
        let t = FileTree::scan_rules(&root, &rules).unwrap();
        assert_eq!(
            names(&t, 0),
            [
                "b_dir", "target", "z_dir", "a.js", "pkg.json", "pkg.lock", "a.js.map", "c.md",
                "B.rs", "a.ts"
            ]
        );
        // Excluded folders hidden; nesting one level.
        rules.sort = SortBy::Name;
        rules.folders_mixed = false;
        rules.hide_excluded = true;
        rules.nesting = vec![
            NestingRule {
                parent: ".ts".into(),
                children: vec![".js".into(), ".js.map".into()],
            },
            NestingRule {
                parent: ".js".into(),
                children: vec![".js.map".into()],
            },
            NestingRule {
                parent: "pkg.json".into(),
                children: vec!["pkg.lock".into()],
            },
        ];
        let t = FileTree::scan_rules(&root, &rules).unwrap();
        assert_eq!(
            names(&t, 0),
            ["b_dir", "z_dir", "a.ts", "B.rs", "c.md", "pkg.json"]
        );
        let ts = t.find(&root.join("a.ts")).unwrap();
        assert_eq!(names(&t, ts), ["a.js", "a.js.map"]);
        let map = t.find(&root.join("a.js.map")).unwrap();
        assert_eq!(t.path(map), "a.js.map");
        assert!(t.nodes[map as usize].nested);
        let lock = t.find(&root.join("pkg.lock")).unwrap();
        assert_eq!(t.path(lock), "pkg.lock");
        assert!(t.nodes[ts as usize].expands() && !t.nodes[ts as usize].is_dir);
        // Members, read when a file's expanded.
        rules.members = Some(MembersOf {
            applies: std::sync::Arc::new(|n: &str| n.ends_with(".rs")),
            read: std::sync::Arc::new(|p: &Path| {
                assert!(p.ends_with("B.rs"));
                vec![Member {
                    label: "S".into(),
                    line: 2,
                    icon: None,
                    children: vec![Member {
                        label: "f()".into(),
                        line: 4,
                        icon: None,
                        children: Vec::new(),
                    }],
                }]
            }),
        });
        let t = FileTree::scan_rules(&root, &rules).unwrap();
        let rs = t.find(&root.join("B.rs")).unwrap();
        assert!(
            t.nodes[rs as usize].unloaded
                && !t.nodes[t.find(&root.join("c.md")).unwrap() as usize].unloaded
        );
        let mut v = TreeView::new(t);
        v.set_scan_rules(rules.clone());
        let row = v.rows.iter().position(|&r| r == rs).unwrap();
        v.set_expanded(row, true);
        assert_eq!(names(&v.tree, rs), ["S"]);
        let s_node = v.tree.nodes[rs as usize].children[0];
        assert_eq!(names(&v.tree, s_node), ["f()"]);
        assert_eq!(v.tree.path(s_node), "B.rs");
        assert_eq!(
            v.tree.nodes[s_node as usize].member.as_ref().unwrap().line,
            2
        );
        // A member is never a selected path (Delete would take its file).
        let srow = v.rows.iter().position(|&r| r == s_node).unwrap();
        v.select(srow);
        assert!(v.selected_paths().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
