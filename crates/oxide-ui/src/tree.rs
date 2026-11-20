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
//!   (DECISIONS.md D-024).

use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use accesskit::{Action, ActionRequest, Node as AkNode, NodeId, Role};
use oxide_render::{Quad, Rect, ShapedLine, TextStyle};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, NamedKey};

use crate::anim::Momentum;
use crate::host::{Cx, PaintCx};
use crate::text_input::{InputResult, TextInput};
use crate::theme;

pub const ROW_HEIGHT: f32 = 22.0;
pub const INDENT: f32 = 18.0;
const SEARCH_HEIGHT: f32 = 26.0;

pub struct Node {
    pub name: Box<str>,
    pub parent: u32,
    pub children: Vec<u32>,
    pub is_dir: bool,
    pub depth: u16,
}

pub struct FileTree {
    pub root: PathBuf,
    /// `nodes[0]` is the root.
    pub nodes: Vec<Node>,
}

impl FileTree {
    /// Scan `root` recursively. Symlinks are listed but not followed.
    pub fn scan(root: &Path) -> io::Result<Self> {
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut nodes = vec![Node {
            name: name.into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
        }];
        let mut stack = vec![(root.to_path_buf(), 0u32)];
        while let Some((dir, id)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<(String, bool)> = entries
                .filter_map(Result::ok)
                .map(|e| {
                    let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                    (e.file_name().to_string_lossy().into_owned(), is_dir)
                })
                .collect();
            children.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            });
            let depth = nodes[id as usize].depth + 1;
            for (name, is_dir) in children {
                let child = nodes.len() as u32;
                if is_dir {
                    stack.push((dir.join(&name), child));
                }
                nodes.push(Node {
                    name: name.into(),
                    parent: id,
                    children: Vec::new(),
                    is_dir,
                    depth,
                });
                nodes[id as usize].children.push(child);
            }
        }
        Ok(Self {
            root: root.to_path_buf(),
            nodes,
        })
    }

    /// Path of `id` relative to the root, `/`-separated.
    pub fn path(&self, mut id: u32) -> String {
        let mut parts = Vec::new();
        while id != 0 {
            parts.push(&*self.nodes[id as usize].name);
            id = self.nodes[id as usize].parent;
        }
        parts.reverse();
        parts.join("/")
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

pub struct TreeView {
    pub tree: FileTree,
    expanded: Vec<bool>,
    /// Visible node ids, in display order.
    rows: Vec<u32>,
    pub selected: usize,
    /// Logical px from the top of the rows.
    pub scroll: f32,
    momentum: Momentum,
    /// Row labels shaped at `label_scale`, by node id.
    labels: HashMap<u32, ShapedLine>,
    label_scale: f32,
    pub focused: bool,
    pub search: Option<TextInput>,
    /// Whether the current query matches any row; updated on each edit so
    /// painting never scans all rows.
    search_matched: bool,
    /// Bounds of the whole view (logical px), set by `paint`.
    pub bounds: Rect,
    style: TextStyle,
    last_click: Option<(std::time::Instant, usize)>,
}

/// Accessibility node ids: the tree itself, the search field, and rows.
pub const A11Y_TREE: NodeId = NodeId(1);
pub const A11Y_SEARCH: NodeId = NodeId(2);
const A11Y_ROW_BASE: u64 = 1 << 32;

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
            momentum: Momentum { velocity: 0.0 },
            labels: HashMap::new(),
            label_scale: 0.0,
            focused: true,
            search: None,
            search_matched: true,
            bounds: Rect::default(),
            style: TextStyle {
                family: theme::UI_FONT.into(),
                size: theme::UI_FONT_SIZE,
                line_height: 1.3,
            },
            last_click: None,
        };
        view.rows = view.visible_descendants(0);
        view.rows.insert(0, 0);
        view
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn node_at(&self, row: usize) -> u32 {
        self.rows[row]
    }

    pub fn selected_node(&self) -> u32 {
        self.rows[self.selected]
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

    pub fn is_expanded(&self, row: usize) -> bool {
        self.expanded[self.rows[row] as usize]
    }

    pub fn set_expanded(&mut self, row: usize, expand: bool) {
        let id = self.rows[row];
        let node = &self.tree.nodes[id as usize];
        if !node.is_dir || self.expanded[id as usize] == expand {
            return;
        }
        if expand {
            self.expanded[id as usize] = true;
            let rows = self.visible_descendants(id);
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

    pub fn expand_all(&mut self) {
        let selected = self.selected_node();
        for (i, n) in self.tree.nodes.iter().enumerate() {
            self.expanded[i] = n.is_dir;
        }
        self.rows = self.visible_descendants(0);
        self.rows.insert(0, 0);
        self.selected = self.rows.iter().position(|&r| r == selected).unwrap_or(0);
    }

    pub fn collapse_all(&mut self) {
        self.expanded.iter_mut().for_each(|e| *e = false);
        self.expanded[0] = true;
        self.rows = self.visible_descendants(0);
        self.rows.insert(0, 0);
        self.selected = 0;
        self.scroll = 0.0;
    }

    fn viewport_height(&self) -> f32 {
        let search = if self.search.is_some() {
            SEARCH_HEIGHT
        } else {
            0.0
        };
        (self.bounds.h - search).max(0.0)
    }

    fn max_scroll(&self) -> f32 {
        (self.rows.len() as f32 * ROW_HEIGHT - self.viewport_height()).max(0.0)
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll());
    }

    pub fn select(&mut self, row: usize) {
        self.selected = row.min(self.rows.len().saturating_sub(1));
        let top = self.selected as f32 * ROW_HEIGHT;
        let vh = self.viewport_height();
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW_HEIGHT > self.scroll + vh {
            self.scroll = top + ROW_HEIGHT - vh;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Row index of the next row (from `from`, in `dir`, wrapping) whose name
    /// matches the current search query.
    fn find_match(&self, from: usize, forward: bool, include_from: bool) -> Option<usize> {
        let query = Query::new(&self.search.as_ref()?.text);
        let n = self.rows.len();
        let start = if include_from { 0 } else { 1 };
        (start..=n).find_map(|i| {
            let row = if forward {
                (from + i) % n
            } else {
                (from + n - i % n) % n
            };
            query
                .matches(&self.tree.nodes[self.rows[row] as usize].name)
                .then_some(row)
        })
    }

    pub fn search_query(&self) -> Option<&str> {
        self.search.as_ref().map(|s| s.text.as_str())
    }

    /// Call after changing the search text: selects the first match at or
    /// after the current selection.
    pub fn search_edited(&mut self) {
        let found = self.find_match(self.selected, true, true);
        self.search_matched = found.is_some();
        if let Some(row) = found {
            self.select(row);
        }
    }

    /// Select the next (or previous) row matching the search, wrapping.
    pub fn next_match(&mut self, forward: bool) {
        if let Some(row) = self.find_match(self.selected, forward, false) {
            self.select(row);
        }
    }

    /// Advance momentum scrolling; returns true while moving.
    pub fn update(&mut self, dt: f32) -> bool {
        let d = self.momentum.step(dt);
        self.scroll_by(d);
        self.momentum.velocity != 0.0
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let top = self.bounds.y
            + if self.search.is_some() {
                SEARCH_HEIGHT
            } else {
                0.0
            };
        if x < self.bounds.x || x >= self.bounds.x + self.bounds.w || y < top {
            return None;
        }
        let row = ((y - top + self.scroll) / ROW_HEIGHT) as usize;
        (row < self.rows.len()).then_some(row)
    }

    /// Handle input. Returns true if the event was consumed.
    pub fn event(&mut self, cx: &mut Cx, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::MouseWheel { delta, .. } => {
                let inside = cx.cursor.is_some_and(|(x, y)| {
                    x >= self.bounds.x
                        && x < self.bounds.x + self.bounds.w
                        && y >= self.bounds.y
                        && y < self.bounds.y + self.bounds.h
                });
                if !inside {
                    return false;
                }
                match delta {
                    MouseScrollDelta::PixelDelta(p) => self.scroll_by(-(p.y as f32) / cx.scale),
                    MouseScrollDelta::LineDelta(_, y) => {
                        self.momentum.velocity -= y * ROW_HEIGHT * 20.0
                    }
                }
                cx.accessibility_changed();
                true
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some((x, y)) = cx.cursor else {
                    return false;
                };
                let Some(row) = self.row_at(x, y) else {
                    return false;
                };
                self.focused = true;
                let depth = self.tree.nodes[self.rows[row] as usize].depth as f32;
                let arrow_x = self.bounds.x + 8.0 + depth * INDENT;
                let now = std::time::Instant::now();
                let double = self
                    .last_click
                    .is_some_and(|(t, r)| r == row && now.duration_since(t).as_millis() < 400);
                self.last_click = Some((now, row));
                if double || (x >= arrow_x - 4.0 && x < arrow_x + 14.0) {
                    let expanded = self.is_expanded(row);
                    self.set_expanded(row, !expanded);
                }
                self.select(row);
                cx.accessibility_changed();
                true
            }
            WindowEvent::KeyboardInput { event: key, .. }
                if key.state == ElementState::Pressed && self.focused =>
            {
                self.key(cx, event, key)
            }
            WindowEvent::Ime(_) if self.focused => {
                let search = self.search.get_or_insert_with(TextInput::default);
                let result = search.handle(event);
                let empty = search.text.is_empty() && search.preedit.is_none();
                if result == InputResult::Edited {
                    self.search_edited();
                }
                if empty {
                    self.search = None;
                }
                cx.accessibility_changed();
                result != InputResult::Ignored
            }
            _ => false,
        }
    }

    fn key(&mut self, cx: &mut Cx, event: &WindowEvent, key: &winit::event::KeyEvent) -> bool {
        let last = self.rows.len().saturating_sub(1);
        let page = (self.viewport_height() / ROW_HEIGHT).floor().max(1.0) as usize;
        let handled = match &key.logical_key {
            Key::Named(NamedKey::Escape) if self.search.is_some() => {
                self.search = None;
                true
            }
            Key::Named(NamedKey::ArrowDown) => {
                if self.search.is_some() {
                    self.next_match(true);
                } else {
                    self.select((self.selected + 1).min(last));
                }
                true
            }
            Key::Named(NamedKey::ArrowUp) => {
                if self.search.is_some() {
                    self.next_match(false);
                } else {
                    self.select(self.selected.saturating_sub(1));
                }
                true
            }
            Key::Named(NamedKey::ArrowRight) if self.search.is_none() => {
                let row = self.selected;
                if self.tree.nodes[self.rows[row] as usize].is_dir {
                    if self.is_expanded(row) {
                        self.select((row + 1).min(last));
                    } else {
                        self.set_expanded(row, true);
                    }
                }
                true
            }
            Key::Named(NamedKey::ArrowLeft) if self.search.is_none() => {
                let row = self.selected;
                let id = self.rows[row];
                if self.tree.nodes[id as usize].is_dir && self.is_expanded(row) {
                    self.set_expanded(row, false);
                } else if id != 0 {
                    let parent = self.tree.nodes[id as usize].parent;
                    if let Some(p) = self.rows[..row].iter().rposition(|&r| r == parent) {
                        self.select(p);
                    }
                }
                true
            }
            Key::Named(NamedKey::PageDown) => {
                self.select((self.selected + page).min(last));
                true
            }
            Key::Named(NamedKey::PageUp) => {
                self.select(self.selected.saturating_sub(page));
                true
            }
            Key::Named(NamedKey::Home) if self.search.is_none() => {
                self.select(0);
                true
            }
            Key::Named(NamedKey::End) if self.search.is_none() => {
                self.select(last);
                true
            }
            Key::Named(NamedKey::Enter) => {
                let row = self.selected;
                let expanded = self.is_expanded(row);
                self.set_expanded(row, !expanded);
                self.search = None;
                true
            }
            _ => {
                // Anything else goes to the speed-search field, opening it on
                // the first printable character (like IntelliJ).
                let opens = key
                    .text
                    .as_deref()
                    .is_some_and(|t| t.chars().all(|c| !c.is_control()) && !t.is_empty());
                if self.search.is_none() && !opens {
                    return false;
                }
                let search = self.search.get_or_insert_with(TextInput::default);
                let result = search.handle(event);
                if result == InputResult::Edited {
                    self.search_edited();
                }
                if self
                    .search
                    .as_ref()
                    .is_some_and(|s| s.text.is_empty() && s.preedit.is_none())
                {
                    self.search = None;
                }
                result != InputResult::Ignored
            }
        };
        if handled {
            cx.accessibility_changed();
        }
        handled
    }

    pub fn paint(&mut self, cx: &mut PaintCx, bounds: Rect) {
        self.bounds = bounds;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        if self.label_scale != cx.scale {
            self.labels.clear();
            self.label_scale = cx.scale;
        }
        let s = cx.scale;
        cx.scene.quad(Quad::fill(bounds, theme::PANEL));
        cx.scene.push_clip(bounds);

        let mut top = bounds.y;
        if let Some(search) = &mut self.search {
            // Search field: "Search for: <query>", red-tinted when nothing matches.
            let matched = search.text.is_empty() || self.search_matched;
            let field = Rect::new(bounds.x, bounds.y, bounds.w, SEARCH_HEIGHT);
            cx.scene.quad(Quad::fill(
                field,
                if matched {
                    theme::BG
                } else {
                    theme::SEARCH_NO_MATCH
                },
            ));
            cx.scene.quad(Quad::fill(
                Rect::new(bounds.x, bounds.y + SEARCH_HEIGHT - 1.0, bounds.w, 1.0),
                theme::FOCUS_RING,
            ));
            let label = cx
                .text
                .shape_line("Search for:", &[], theme::TEXT_MUTED, &self.style, s);
            let ty = bounds.y + (SEARCH_HEIGHT - label.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &label, (bounds.x + 8.0, ty));
            search.paint(
                cx,
                (bounds.x + 16.0 + label.width / s, ty),
                &self.style,
                theme::TEXT,
            );
            top += SEARCH_HEIGHT;
        }

        let rows_rect = Rect::new(bounds.x, top, bounds.w, bounds.y + bounds.h - top);
        cx.scene.push_clip(rows_rect);
        let first = (self.scroll / ROW_HEIGHT) as usize;
        let count = (rows_rect.h / ROW_HEIGHT) as usize + 2;
        let query = self.search.as_ref().map(|s| s.text.clone());
        for row in first..(first + count).min(self.rows.len()) {
            let id = self.rows[row];
            let node = &self.tree.nodes[id as usize];
            let y = top + row as f32 * ROW_HEIGHT - self.scroll;
            if row == self.selected {
                let color = if self.focused {
                    theme::SELECTION
                } else {
                    theme::SELECTION_INACTIVE
                };
                cx.scene.quad(Quad::fill(
                    Rect::new(bounds.x, y, bounds.w, ROW_HEIGHT),
                    color,
                ));
            }
            let x = bounds.x + 8.0 + node.depth as f32 * INDENT;
            if node.is_dir {
                // Disclosure triangle, drawn as a small rotated-looking glyph.
                let arrow = if self.expanded[id as usize] {
                    "▾"
                } else {
                    "▸"
                };
                let line = self
                    .labels
                    .entry(u32::MAX - u32::from(self.expanded[id as usize]))
                    .or_insert_with(|| {
                        cx.text
                            .shape_line(arrow, &[], theme::DIRECTORY, &self.style, s)
                    });
                let ay = y + (ROW_HEIGHT - line.height / s) / 2.0;
                cx.text.paint_line(cx.scene, line, (x, ay));
            }
            let style = &self.style;
            let line = self
                .labels
                .entry(id)
                .or_insert_with(|| cx.text.shape_line(&node.name, &[], theme::TEXT, style, s));
            let lx = x + 16.0;
            let ly = y + (ROW_HEIGHT - line.height / s) / 2.0;
            if let Some(ranges) = query.as_deref().and_then(|q| match_ranges(&node.name, q)) {
                for r in ranges {
                    let x0 = lx + line.x_for_byte(r.start) / s;
                    let x1 = lx + line.x_for_byte(r.end) / s;
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(x0, y + 3.0, x1 - x0, ROW_HEIGHT - 6.0),
                            theme::SEARCH_MATCH,
                        )
                        .rounded(3.0),
                    );
                }
            }
            cx.text.paint_line(cx.scene, line, (lx, ly));
        }
        cx.scene.pop_clip();
        cx.scene.pop_clip();

        // Keep the label cache near the viewport.
        if self.labels.len() > 4 * count + 256 {
            let keep: std::collections::HashSet<u32> = self.rows
                [first.saturating_sub(2 * count)..(first + 3 * count).min(self.rows.len())]
                .iter()
                .copied()
                .collect();
            self.labels
                .retain(|k, _| keep.contains(k) || *k >= u32::MAX - 1);
        }
    }

    /// Rows exposed to accessibility: the viewport plus a page either side.
    fn a11y_rows(&self) -> Range<usize> {
        let page = (self.viewport_height() / ROW_HEIGHT) as usize + 1;
        let first = (self.scroll / ROW_HEIGHT) as usize;
        first.saturating_sub(page)..(first + 2 * page).min(self.rows.len())
    }

    pub fn row_node_id(&self, row: usize) -> NodeId {
        NodeId(A11Y_ROW_BASE + self.rows[row] as u64)
    }

    /// Accessibility nodes for the tree (and search field, if open). Bounds
    /// are physical px. Returns `(nodes, focused node)`.
    pub fn accessibility(&self, scale: f32) -> (Vec<(NodeId, AkNode)>, NodeId) {
        let px = |r: Rect| accesskit::Rect {
            x0: (r.x * scale) as f64,
            y0: (r.y * scale) as f64,
            x1: ((r.x + r.w) * scale) as f64,
            y1: ((r.y + r.h) * scale) as f64,
        };
        let mut nodes = Vec::new();
        let mut tree = AkNode::new(Role::Tree);
        tree.set_label("Project");
        tree.set_bounds(px(self.bounds));
        tree.add_action(Action::Focus);

        let top = self.bounds.y
            + if self.search.is_some() {
                SEARCH_HEIGHT
            } else {
                0.0
            };
        let mut children = Vec::new();
        if let Some(search) = &self.search {
            let mut field = AkNode::new(Role::SearchInput);
            field.set_label("Search for");
            field.set_value(search.display().0);
            field.set_bounds(px(Rect::new(
                self.bounds.x,
                self.bounds.y,
                self.bounds.w,
                SEARCH_HEIGHT,
            )));
            children.push(A11Y_SEARCH);
            nodes.push((A11Y_SEARCH, field));
        }
        for row in self.a11y_rows() {
            let id = self.rows[row];
            let node = &self.tree.nodes[id as usize];
            let mut item = AkNode::new(Role::TreeItem);
            item.set_label(&*node.name);
            item.set_level(node.depth as usize + 1);
            item.set_selected(row == self.selected);
            let y = top + row as f32 * ROW_HEIGHT - self.scroll;
            item.set_bounds(px(Rect::new(self.bounds.x, y, self.bounds.w, ROW_HEIGHT)));
            item.add_action(Action::Focus);
            item.add_action(Action::Click);
            item.add_action(Action::ScrollIntoView);
            if node.is_dir {
                item.set_expanded(self.expanded[id as usize]);
                item.add_action(if self.expanded[id as usize] {
                    Action::Collapse
                } else {
                    Action::Expand
                });
            }
            let nid = self.row_node_id(row);
            children.push(nid);
            nodes.push((nid, item));
        }
        tree.set_children(children);
        nodes.push((A11Y_TREE, tree));

        let focus = if !self.focused {
            A11Y_TREE
        } else if self.search.is_some() {
            A11Y_SEARCH
        } else {
            self.row_node_id(self.selected)
        };
        (nodes, focus)
    }

    /// Handle an assistive-technology action targeting a row.
    pub fn accessibility_action(&mut self, request: &ActionRequest) -> bool {
        if request.target_node == A11Y_TREE && request.action == Action::Focus {
            self.focused = true;
            return true;
        }
        let Some(id) = request.target_node.0.checked_sub(A11Y_ROW_BASE) else {
            return false;
        };
        let Some(row) = self.rows.iter().position(|&r| r as u64 == id) else {
            return false;
        };
        match request.action {
            Action::Focus | Action::Click | Action::ScrollIntoView => {
                self.focused = true;
                self.select(row);
            }
            Action::Expand => self.set_expanded(row, true),
            Action::Collapse => self.set_expanded(row, false),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    /// root/{a/{x, y}, b/{z}, f}
    fn sample() -> TreeView {
        let mut nodes = vec![Node {
            name: "root".into(),
            parent: 0,
            children: vec![1, 2, 3],
            is_dir: true,
            depth: 0,
        }];
        let mut add = |name: &str, parent: u32, is_dir: bool, depth: u16, children: Vec<u32>| {
            nodes.push(Node {
                name: name.into(),
                parent,
                children,
                is_dir,
                depth,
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
        })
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

    #[test]
    fn accessibility_tree_exposes_rows_focus_and_actions() {
        let mut v = sample();
        v.bounds = Rect::new(0.0, 0.0, 200.0, 400.0);
        v.set_expanded(1, true); // rows: root, a, x.rs, y.rs, b, f.rs
        v.select(2);
        let (nodes, focus) = v.accessibility(2.0);
        let find = |id: NodeId| {
            nodes
                .iter()
                .find(|(n, _)| *n == id)
                .map(|(_, n)| n)
                .unwrap()
        };

        let tree = find(A11Y_TREE);
        assert_eq!(tree.role(), Role::Tree);
        assert_eq!(
            tree.children().len(),
            6,
            "every row is in or near the viewport"
        );

        let a = find(v.row_node_id(1));
        assert_eq!(a.role(), Role::TreeItem);
        assert_eq!(a.label(), Some("a"));
        assert_eq!(a.level(), Some(2));
        assert_eq!(a.is_expanded(), Some(true));
        assert!(a.supports_action(Action::Collapse));
        // Bounds are physical px: row 1 at y = 22 logical = 44 physical.
        assert_eq!(a.bounds().unwrap().y0, 44.0);

        assert_eq!(focus, v.row_node_id(2), "focus follows the selection");
        assert_eq!(find(v.row_node_id(2)).is_selected(), Some(true));

        // Collapse "a" via an assistive-technology action.
        let req = ActionRequest {
            action: Action::Collapse,
            target_tree: accesskit::TreeId::ROOT,
            target_node: v.row_node_id(1),
            data: None,
        };
        assert!(v.accessibility_action(&req));
        assert_eq!(v.rows, vec![0, 1, 2, 3]);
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
}
