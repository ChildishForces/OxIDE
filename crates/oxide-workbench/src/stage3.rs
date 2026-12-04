//! Compare HEAD, Staged and Local Versions (D-656), IntelliJ's
//! `GitStageCompareThreeVersionsAction`: a file's version at `HEAD` on the
//! left, its staged version in the middle, and the file itself (the live
//! document, editable) on the right.
//!
//! - What's staged joins the left to the middle; what isn't, the middle to
//!   the right, each change a band (blue changed, green added, grey
//!   removed), its lines tinted and what changed in them brighter.
//! - **»** on a staged change puts it back as `HEAD` has it (unstages
//!   it); **«** on an unstaged one stages it. Stage Lines and Unstage
//!   Lines take the lines selected on the right or in the middle.
//! - The three scroll as one, as the merge view's (D-314): each change as
//!   long as its longest side.
//! - Previous and next difference (⇧F7, F7) go through both kinds.
//! - The staged version is editable, as IntelliJ's index document: what's
//!   typed there goes into the index when documents are saved (⌘S, leaving
//!   the app, closing the tab), and before an arrow or line action. The
//!   arrows and line actions work on the texts shown, so what's typed and
//!   what they do make one new index.

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_git::LineChange;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{IconBar, Label, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::diff::{ArrowSide, Arrows, Band, Divider, y_of};

/// What a divider's arrow asked: unstage (the left's), or stage (the
/// right's), change `k` of its side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Unstage(usize),
    Stage(usize),
}

#[derive(Default)]
struct Requests {
    asks: Vec<Ask>,
    next: bool,
    prev: bool,
}

/// A change for the workbench to make: the index's new text for the
/// file (an arrow's, a line action's, or what was typed, saved).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    SetIndex(String),
}

pub struct ThreeWayTab {
    pub container: WidgetId,
    pub path: PathBuf,
    head: WidgetId,
    staged: WidgetId,
    local: WidgetId,
    dividers: (WidgetId, WidgetId),
    counter: WidgetId,
    head_text: String,
    index_text: String,
    /// `HEAD` against the index (staged), the index against the file
    /// (unstaged), and the file's version they were found at.
    staged_changes: Vec<LineChange>,
    local_changes: Vec<LineChange>,
    version: Option<u64>,
    /// The staged pane's version last seen, and whether what's typed there
    /// isn't in the index yet.
    staged_version: Option<u64>,
    unsaved: bool,
    requests: Rc<RefCell<Requests>>,
    sink: Rc<std::cell::Cell<f32>>,
    v: f32,
    scrolls: (f32, f32, f32),
    shown: Option<[f32; 6]>,
    opened: bool,
    counter_text: String,
}

/// A stretch of the aligned layout: each pane's first row and how many,
/// starting at `v` along it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seg {
    v: f32,
    start: [f32; 3],
    len: [f32; 3],
}

impl Seg {
    fn len(&self) -> f32 {
        self.len.iter().copied().fold(0.0, f32::max)
    }
}

/// The changes grouped by the index's lines they touch: each group's
/// lines at `HEAD`, in the index and in the file.
pub fn groups(staged: &[LineChange], local: &[LineChange]) -> Vec<[Range<usize>; 3]> {
    // Each change's lines in the index (a removal's: the point).
    let mut spans: Vec<(usize, usize)> = staged
        .iter()
        .map(|c| (c.new.start, c.new.end))
        .chain(local.iter().map(|c| (c.old.start, c.old.end)))
        .collect();
    spans.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in spans {
        match merged.last_mut() {
            Some(last) if s <= last.1 && (s < last.1 || s == last.0 || e == s) => {
                last.1 = last.1.max(e);
            }
            _ => merged.push((s, e)),
        }
    }
    let delta = |c: &LineChange| c.new.len() as isize - c.old.len() as isize;
    merged
        .into_iter()
        .map(|(s, e)| {
            let in_group_staged = |c: &&LineChange| c.new.start >= s && c.new.end <= e.max(s);
            let in_group_local = |c: &&LineChange| c.old.start >= s && c.old.end <= e.max(s);
            let before_staged: isize = staged
                .iter()
                .filter(|c| c.new.end <= s && c.new.start < s)
                .map(delta)
                .sum();
            let within_staged: isize = staged.iter().filter(in_group_staged).map(delta).sum();
            let head_start = (s as isize - before_staged).max(0) as usize;
            let head_end = (head_start as isize + (e - s) as isize - within_staged)
                .max(head_start as isize) as usize;
            let before_local: isize = local
                .iter()
                .filter(|c| c.old.end <= s && c.old.start < s)
                .map(delta)
                .sum();
            let within_local: isize = local.iter().filter(in_group_local).map(delta).sum();
            let local_start = (s as isize + before_local).max(0) as usize;
            let local_end = (local_start as isize + (e - s) as isize + within_local)
                .max(local_start as isize) as usize;
            [head_start..head_end, s..e, local_start..local_end]
        })
        .collect()
}

fn segments(groups: &[[Range<usize>; 3]], counts: [usize; 3]) -> Vec<Seg> {
    let mut out = Vec::new();
    let (mut at, mut v) = ([0usize; 3], 0.0f32);
    let mut push = |from: [usize; 3], to: [usize; 3], v: &mut f32| {
        let len = [0, 1, 2].map(|i| to[i].saturating_sub(from[i]) as f32);
        let g = Seg {
            v: *v,
            start: from.map(|x| x as f32),
            len,
        };
        *v += g.len();
        out.push(g);
    };
    for g in groups {
        let start = [g[0].start, g[1].start, g[2].start];
        let end = [g[0].end, g[1].end, g[2].end];
        push(at, start, &mut v);
        push(start, end, &mut v);
        at = end;
    }
    push(at, counts, &mut v);
    out
}

fn rows_at(segs: &[Seg], v: f32) -> [f32; 3] {
    let Some(last) = segs.last() else {
        return [v; 3];
    };
    let seg = segs.iter().rev().find(|g| v >= g.v).unwrap_or(&segs[0]);
    let t = (v - seg.v).max(0.0);
    if std::ptr::eq(seg, last) && t > seg.len() {
        let over = t - seg.len();
        return [0, 1, 2].map(|i| seg.start[i] + seg.len[i] + over);
    }
    [0, 1, 2].map(|i| seg.start[i] + t.min(seg.len[i]))
}

fn v_of(segs: &[Seg], row: f32, pane: usize) -> f32 {
    for g in segs {
        let (start, len) = (g.start[pane], g.len[pane]);
        if len > 0.0 && row >= start && row < start + len {
            return g.v + (row - start);
        }
    }
    match segs.last() {
        Some(g) => g.v + g.len() + (row - g.start[pane] - g.len[pane]).max(0.0),
        None => row,
    }
}

fn tint(c: &LineChange) -> theme::Token {
    match c.kind {
        oxide_git::LineChangeKind::Added => theme::DIFF_ADDED,
        oxide_git::LineChangeKind::Modified => theme::DIFF_MODIFIED,
        oxide_git::LineChangeKind::Deleted => theme::DIFF_DELETED,
    }
}

impl ThreeWayTab {
    /// The three versions of `path` (`rel`: as titled): `HEAD`'s, the
    /// index's, and `local`, a view of the file's document.
    pub fn new(
        tree: &mut WidgetTree,
        path: PathBuf,
        rel: &str,
        head: String,
        index: String,
        local: EditorView,
        highlight: &dyn Fn() -> oxide_editor::Highlighter,
    ) -> Self {
        let titles = [
            format!("HEAD  \u{b7}  {rel}"),
            "Staged".to_string(),
            "Local".to_string(),
        ];
        Self::build(tree, path, titles, head, index, local, highlight, true)
    }

    /// Three fixed versions side by side, read-only, without arrows (S24:
    /// a merge's first parent, its result and its second parent).
    pub fn fixed(
        tree: &mut WidgetTree,
        path: PathBuf,
        titles: [String; 3],
        texts: [String; 3],
        highlight: &dyn Fn() -> oxide_editor::Highlighter,
    ) -> Self {
        let [left, middle, right] = texts;
        let mut local = EditorView::new(&right, None, highlight());
        local.buffer.set_read_only(true);
        Self::build(tree, path, titles, left, middle, local, highlight, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        tree: &mut WidgetTree,
        path: PathBuf,
        titles: [String; 3],
        head: String,
        index: String,
        mut local: EditorView,
        highlight: &dyn Fn() -> oxide_editor::Highlighter,
        arrows: bool,
    ) -> Self {
        let requests: Rc<RefCell<Requests>> = Rc::default();
        let container = tree.add(Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }));
        let pad = LengthPercentage::length(8.0);
        let bar = tree.add_child(
            container,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                align_items: AlignItems::CENTER,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(8.0),
                    height: LengthPercentage::length(0.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(4.0),
                    right: pad,
                    top: LengthPercentage::length(4.0),
                    bottom: LengthPercentage::length(2.0),
                },
                ..Default::default()
            }),
        );
        let r = requests.clone();
        tree.add_child(
            bar,
            IconBar::new(vec![
                (
                    oxide_ui::icons::arrow_up().clone(),
                    "Previous Difference  ⇧F7".into(),
                ),
                (
                    oxide_ui::icons::arrow_down().clone(),
                    "Next Difference  F7".into(),
                ),
            ])
            .on_click(move |_, i| {
                let mut r = r.borrow_mut();
                if i == 0 {
                    r.prev = true;
                } else {
                    r.next = true;
                }
            }),
        );
        let counter = tree.add_child(bar, Label::new("").color(theme::UI_TEXT_SECONDARY));
        let header = tree.add_child(
            container,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad,
                    right: pad,
                    top: LengthPercentage::length(4.0),
                    bottom: LengthPercentage::length(6.0),
                },
                ..Default::default()
            }),
        );
        let third = || Style {
            flex_grow: 1.0,
            flex_basis: Dimension::length(0.0),
            ..Default::default()
        };
        for t in titles {
            tree.add_child(
                header,
                Label::new(t)
                    .color(theme::UI_TEXT_SECONDARY)
                    .with_style(third())
                    .elide(),
            );
        }
        let body = tree.add_child(
            container,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        let sink: Rc<std::cell::Cell<f32>> = Rc::default();
        let pane = |text: &str| {
            let mut e = EditorView::new(text, None, highlight());
            e.buffer.set_read_only(true);
            e.set_minimap(false);
            e.set_line_backgrounds_in_gutter(true);
            e.set_scroll_sink(Some(sink.clone()));
            e.set_track(false);
            // Save All reaches the workbench, which saves the staged pane
            // into the index (D-657).
            e.set_owner_saves(true);
            e
        };
        let head_id = tree.add_child(body, pane(&head));
        let r = requests.clone();
        let dl = tree.add_child(
            body,
            Divider::new(arrows.then(|| Arrows {
                side: ArrowSide::Left,
                tip: "Unstage",
                ignore: false,
                on_click: Rc::new(move |k, _| r.borrow_mut().asks.push(Ask::Unstage(k))),
            })),
        );
        let mut staged_pane = pane(&index);
        staged_pane.buffer.set_read_only(!arrows);
        let staged_id = tree.add_child(body, staged_pane);
        let r = requests.clone();
        let dr = tree.add_child(
            body,
            Divider::new(arrows.then(|| Arrows {
                side: ArrowSide::Right,
                tip: "Stage",
                ignore: false,
                on_click: Rc::new(move |k, _| r.borrow_mut().asks.push(Ask::Stage(k))),
            })),
        );
        local.set_minimap(false);
        local.set_line_backgrounds_in_gutter(true);
        local.set_scroll_sink(Some(sink.clone()));
        let local_id = tree.add_child(body, local);
        let staged_changes = oxide_git::line_changes(&head, &index);
        Self {
            container,
            path,
            head: head_id,
            staged: staged_id,
            local: local_id,
            dividers: (dl, dr),
            counter,
            head_text: head,
            index_text: index,
            staged_changes,
            local_changes: Vec::new(),
            version: None,
            staged_version: None,
            unsaved: false,
            requests,
            sink,
            v: f32::NAN,
            scrolls: (f32::NAN, f32::NAN, f32::NAN),
            shown: None,
            opened: false,
            counter_text: String::new(),
        }
    }

    /// The three panes (for the editor settings).
    pub fn panes(&self) -> [WidgetId; 3] {
        [self.head, self.staged, self.local]
    }

    /// Which pane `w` is: 0 `HEAD`, 1 staged, 2 local.
    pub fn pane_of(&self, w: WidgetId) -> Option<usize> {
        self.panes().iter().position(|p| *p == w)
    }

    /// New texts at `HEAD` and in the index (the index changed; `None`: a
    /// stale read, the index as shown stays). What's typed in the staged
    /// pane and not yet saved stays too.
    pub fn set_texts(&mut self, tree: &mut WidgetTree, head: String, index: Option<String>) {
        let index = match index {
            Some(i) if !self.unsaved => i,
            _ => self.index_text.clone(),
        };
        Self::replace(tree, self.head, &head, true);
        Self::replace(tree, self.staged, &index, false);
        self.staged_version = self.pane_version(tree, self.staged);
        self.staged_changes = oxide_git::line_changes(&head, &index);
        self.head_text = head;
        self.index_text = index;
        self.version = None;
        self.shown = None;
    }

    /// A pane's text replaced (an undoable edit), if it differs.
    fn replace(tree: &mut WidgetTree, pane: WidgetId, text: &str, read_only: bool) {
        if let Some(e) = tree.get_mut::<EditorView>(pane)
            && e.buffer.text() != text
        {
            e.buffer.set_read_only(false);
            let all = 0..e.buffer.len_chars();
            e.buffer.apply_edits(vec![(all, text.to_string())], 0);
            e.buffer.set_read_only(read_only);
        }
        let f = tree.frame(pane);
        tree.invalidate(f);
    }

    fn pane_version(&self, tree: &mut WidgetTree, pane: WidgetId) -> Option<u64> {
        tree.get_mut_quiet::<EditorView>(pane)
            .map(|e| e.buffer.version())
    }

    /// The staged pane's text, unsaved: taken to be put in the index (a
    /// save, the tab closing).
    pub fn take_unsaved(&mut self) -> Option<String> {
        std::mem::take(&mut self.unsaved).then(|| self.index_text.clone())
    }

    /// The index's new text shown at once (an arrow's or a line action's)
    /// and handed back to be written.
    fn set_index(&mut self, tree: &mut WidgetTree, text: String) -> Effect {
        Self::replace(tree, self.staged, &text, false);
        self.staged_version = self.pane_version(tree, self.staged);
        self.staged_changes = oxide_git::line_changes(&self.head_text, &text);
        self.index_text = text.clone();
        self.unsaved = false;
        self.version = None;
        self.shown = None;
        Effect::SetIndex(text)
    }

    fn local_text(&self, tree: &mut WidgetTree) -> String {
        tree.get_mut_quiet::<EditorView>(self.local)
            .map(|e| e.buffer.text())
            .unwrap_or_default()
    }

    /// Stage Lines from the right pane: the file's changes on its lines
    /// `rows` (the caret's change, empty) into the index.
    pub fn stage_lines(&mut self, tree: &mut WidgetTree, rows: Range<usize>) -> Effect {
        let local = self.local_text(tree);
        let sel = crate::partial::lines_only(&self.index_text, &local, rows);
        let text = crate::partial::content(&self.index_text, &local, &sel);
        self.set_index(tree, text)
    }

    /// Unstage Lines from the middle pane: what's staged on its lines
    /// `rows` put back as `HEAD` has it.
    pub fn unstage_lines(&mut self, tree: &mut WidgetTree, rows: Range<usize>) -> Effect {
        let sel = crate::partial::lines_except(&self.head_text, &self.index_text, rows);
        let text = crate::partial::content(&self.head_text, &self.index_text, &sel);
        self.set_index(tree, text)
    }

    /// The index's text for an arrow: change `k`, staged or unstaged.
    fn arrow(&self, tree: &mut WidgetTree, a: Ask) -> Option<String> {
        match a {
            Ask::Unstage(k) => {
                let c = self.staged_changes.get(k)?;
                Some(crate::staging::unstaged_without(
                    &self.head_text,
                    &self.index_text,
                    c.new.clone(),
                ))
            }
            Ask::Stage(k) => {
                let c = self.local_changes.get(k)?;
                let local = self.local_text(tree);
                Some(crate::staging::staged_with(
                    &self.index_text,
                    &local,
                    c.new.clone(),
                ))
            }
        }
    }

    /// An arrow clicked (tests).
    #[cfg(test)]
    pub fn ask_for_tests(&self, a: Ask) {
        self.requests.borrow_mut().asks.push(a);
    }

    /// The staged changes shown (tests).
    #[cfg(test)]
    pub fn staged_count_for_tests(&self) -> usize {
        self.staged_changes.len()
    }

    /// Previous or next difference (⇧F7, F7).
    pub fn go(&mut self, forward: bool) {
        let mut r = self.requests.borrow_mut();
        if forward {
            r.next = true;
        } else {
            r.prev = true;
        }
    }

    /// Each frame: re-diff after the file changes, tint, keep the panes
    /// level; the arrows' asks as changes for the workbench to make.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<Effect> {
        let asked = std::mem::take(&mut *self.requests.borrow_mut());
        let version = tree.get_mut_quiet::<EditorView>(self.local).map(|e| {
            let rects = e.sync_shared();
            (e.buffer.version(), rects)
        });
        let Some((version, rects)) = version else {
            return Vec::new();
        };
        for r in rects {
            tree.invalidate(r);
        }
        // Typed in the staged pane: the index as shown, to be saved.
        let staged_version = self.pane_version(tree, self.staged);
        if staged_version != self.staged_version {
            self.staged_version = staged_version;
            let text = tree
                .get_mut_quiet::<EditorView>(self.staged)
                .map(|e| e.buffer.text())
                .unwrap_or_default();
            if text != self.index_text {
                self.staged_changes = oxide_git::line_changes(&self.head_text, &text);
                self.index_text = text;
                self.unsaved = true;
                self.version = None;
            }
        }
        if self.version != Some(version) {
            self.version = Some(version);
            let local = tree
                .get_mut_quiet::<EditorView>(self.local)
                .map(|e| e.buffer.text())
                .unwrap_or_default();
            self.local_changes = oxide_git::line_changes(&self.index_text, &local);
            self.tint(tree, &local);
            self.shown = None;
        }
        let mut out = Vec::new();
        for a in asked.asks {
            if let Some(text) = self.arrow(tree, a) {
                out.push(self.set_index(tree, text));
                // The file against the new index.
                let local = self.local_text(tree);
                self.local_changes = oxide_git::line_changes(&self.index_text, &local);
                self.tint(tree, &local);
            }
        }
        let gs = groups(&self.staged_changes, &self.local_changes);
        if !self.opened && !gs.is_empty() {
            self.opened = true;
            self.navigate(tree, &gs, Some(0));
        } else if asked.next || asked.prev {
            let at = self.current_group(&gs);
            let target = if asked.next {
                at.map_or(Some(0), |i| (i + 1 < gs.len()).then_some(i + 1))
            } else {
                at.and_then(|i| i.checked_sub(1))
            };
            if target.is_some() {
                self.navigate(tree, &gs, target);
            }
        }
        self.update_counter(tree, gs.len());
        self.sync_scrolls(tree, &gs);
        out
    }

    /// The group at the panes' middle.
    fn current_group(&self, gs: &[[Range<usize>; 3]]) -> Option<usize> {
        let counts = [0, 0, 0];
        let segs = segments(gs, counts);
        let mid = rows_at(&segs, self.v)[1];
        gs.iter().rposition(|g| (g[1].start as f32) <= mid + 0.5)
    }

    fn navigate(&mut self, tree: &mut WidgetTree, gs: &[[Range<usize>; 3]], k: Option<usize>) {
        let Some(g) = k.and_then(|k| gs.get(k)) else {
            return;
        };
        let counts = [self.head, self.staged, self.local].map(|w| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0, |e| e.buffer.line_count())
        });
        let segs = segments(gs, counts);
        self.v = v_of(&segs, g[1].start as f32, 1);
        if let Some(e) = tree.get_mut_quiet::<EditorView>(self.local) {
            let at = e.buffer.line_col_to_char(g[2].start, 0);
            e.buffer.set_caret(at, false);
        }
        self.shown = None;
    }

    fn update_counter(&mut self, tree: &mut WidgetTree, n: usize) {
        let text = match n {
            0 => "No differences".to_string(),
            1 => "1 difference".to_string(),
            n => format!("{n} differences"),
        };
        if text != self.counter_text {
            if let Some(l) = tree.get_mut::<Label>(self.counter) {
                l.set_text(text.clone());
            }
            self.counter_text = text;
        }
    }

    /// Each pane's changed lines tinted, the words that changed brighter.
    fn tint(&self, tree: &mut WidgetTree, local: &str) {
        let (head_bg, staged_new) = crate::diff::backgrounds(
            &self.head_text,
            &self.index_text,
            &self.staged_changes,
            crate::diff::Granularity::Words,
            crate::diff::Whitespace::Exact,
        );
        let (staged_old, local_bg) = crate::diff::backgrounds(
            &self.index_text,
            local,
            &self.local_changes,
            crate::diff::Granularity::Words,
            crate::diff::Whitespace::Exact,
        );
        let mut staged_bg = staged_new;
        staged_bg.0.extend(staged_old.0);
        staged_bg.1.extend(staged_old.1);
        for (pane, (lines, chars)) in [
            (self.head, head_bg),
            (self.staged, staged_bg),
            (self.local, local_bg),
        ] {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(pane)
                && e.set_backgrounds(lines, chars)
            {
                let f = tree.frame(pane);
                tree.invalidate(f);
            }
        }
    }

    fn sync_scrolls(&mut self, tree: &mut WidgetTree, gs: &[[Range<usize>; 3]]) {
        let panes = [self.head, self.staged, self.local];
        let scroll = |tree: &mut WidgetTree, w| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0.0, |e| e.scroll_y)
        };
        let line_h = tree
            .get_mut_quiet::<EditorView>(self.local)
            .map_or(oxide_editor::LINE_HEIGHT, |e| e.line_height());
        let half = (tree.frame(self.local).h / line_h / 2.0).max(0.0);
        let now = panes.map(|w| scroll(tree, w));
        let counts = panes.map(|w| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0, |e| e.buffer.line_count())
        });
        let segs = segments(gs, counts);
        let (pl, pc, pr) = self.scrolls;
        let dy = self.sink.replace(0.0);
        if self.v.is_nan() {
            self.v = v_of(&segs, now[2] / line_h + half, 2);
        } else if dy != 0.0 {
            self.v += dy / line_h;
        } else if now[2] != pr {
            self.v = v_of(&segs, now[2] / line_h + half, 2);
        } else if now[1] != pc {
            self.v = v_of(&segs, now[1] / line_h + half, 1);
        } else if now[0] != pl {
            self.v = v_of(&segs, now[0] / line_h + half, 0);
        }
        let end = segs.last().map_or(0.0, |g| g.v + g.len());
        self.v = self.v.clamp(half.min(end), end.max(half));
        let rows = rows_at(&segs, self.v);
        for (w, row) in panes.into_iter().zip(rows) {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(w) {
                let before = e.scroll_y;
                e.set_scroll_y((row - half) * line_h);
                if e.scroll_y != before {
                    let f = tree.frame(w);
                    tree.invalidate(f);
                }
            }
        }
        let s = panes.map(|w| scroll(tree, w));
        self.scrolls = (s[0], s[1], s[2]);
        let tops = panes.map(|w| tree.frame(w).y);
        let shown = Some([s[0], s[1], s[2], tops[0], tops[1], tops[2]]);
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        let y = |tree: &mut WidgetTree, w, line: usize| y_of(tree, w, line as f32, line_h);
        let band = |tree: &mut WidgetTree, a: WidgetId, b: WidgetId, c: &LineChange| -> Band {
            (
                y(tree, a, c.old.start),
                y(tree, a, c.old.end),
                y(tree, b, c.new.start),
                y(tree, b, c.new.end),
                tint(c).get(),
                true,
            )
        };
        let left: Vec<Band> = self
            .staged_changes
            .clone()
            .iter()
            .map(|c| band(tree, self.head, self.staged, c))
            .collect();
        let right: Vec<Band> = self
            .local_changes
            .clone()
            .iter()
            .map(|c| band(tree, self.staged, self.local, c))
            .collect();
        for (d, bands, a, b) in [
            (self.dividers.0, left, (s[0], tops[0]), (s[1], tops[1])),
            (self.dividers.1, right, (s[1], tops[1]), (s[2], tops[2])),
        ] {
            if let Some(div) = tree.get_mut::<Divider>(d) {
                div.bands = bands;
                div.left = a;
                div.right = b;
                div.line = line_h;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_group_by_the_index_lines_they_touch() {
        // HEAD a b c d; index a B c d (b staged); file a B c d e (e not).
        let staged = oxide_git::line_changes("a\nb\nc\nd\n", "a\nB\nc\nd\n");
        let local = oxide_git::line_changes("a\nB\nc\nd\n", "a\nB\nc\nd\ne\n");
        assert_eq!(
            groups(&staged, &local),
            [[1..2, 1..2, 1..2], [4..4, 4..4, 4..5]]
        );
        // The same line staged and changed again: one group.
        let staged = oxide_git::line_changes("a\nb\n", "a\nB\n");
        let local = oxide_git::line_changes("a\nB\n", "a\nBB\nx\n");
        assert_eq!(groups(&staged, &local), [[1..2, 1..2, 1..3]]);
    }
}
