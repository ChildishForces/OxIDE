//! The merge view (D-308), as IntelliJ's Merge Revisions: a conflicted
//! file's version on your branch at the left, theirs at the right, and the
//! result between them, starting as the common base.
//!
//! - Each change either side made to the base is a **chunk**, joined to the
//!   result by a band: blue changed, green added, grey deleted, red where
//!   both sides changed the same lines differently (a conflict).
//! - **»** on the left takes your change into the result, **«** on the
//!   right theirs, **×** ignores a side's change. A conflict takes both
//!   sides (one after the other) or one and ignores the other; any other
//!   chunk is done with one.
//! - The toolbar: previous and next unresolved change (⇧F7, F7), what's
//!   left ("2 changes · 1 conflict"), Apply Non-Conflicting Changes,
//!   Accept Left and Accept Right (the whole file), and **Apply**, which
//!   writes the result and marks the file resolved (`git add`).
//! - The result is an editor: type in it freely. Chunks are found in it
//!   again after each edit by diffing it against the base, so they stay put
//!   however it's edited.
//! - The panes scroll as one (D-314): each chunk as long as its longest
//!   side, the shorter panes waiting at its end; only the result has a
//!   scrollbar.

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::Color;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Button, IconBar, Label, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_vcs::merge::{Chunk, ChunkKind, Sides};

use crate::diff::{ArrowSide, Arrows, Band, Divider, y_of};

const MODIFIED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_MODIFIED;
const ADDED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_ADDED;
const DELETED: oxide_ui::theme::Token = oxide_ui::theme::MERGE_DELETED;
const CONFLICT: oxide_ui::theme::Token = oxide_ui::theme::MERGE_CONFLICT;
/// The words that changed within a chunk's lines (D-313), brighter.
const MODIFIED_WORD: oxide_ui::theme::Token = oxide_ui::theme::DIFF_MODIFIED_WORD;
const CONFLICT_WORD: oxide_ui::theme::Token = oxide_ui::theme::MERGE_CONFLICT_WORD;
const STRIPE_CHANGE: oxide_ui::theme::Token = oxide_ui::theme::DIFF_STRIPE_MODIFIED;
const STRIPE_CONFLICT: oxide_ui::theme::Token = oxide_ui::theme::MERGE_STRIPE_CONFLICT;

/// Yours (left) or theirs (right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Ours,
    Theirs,
}

/// What the toolbar and dividers asked for since the last sync.
#[derive(Default)]
struct Requests {
    /// A chunk's side taken into the result, or ignored (`true`).
    chunk: Vec<(usize, Side, bool)>,
    next: bool,
    prev: bool,
    /// Apply Non-Conflicting Changes (S15): from one side, or (`None`)
    /// both.
    non_conflicting: Option<Option<Side>>,
    /// Resolve Simple Conflicts (S15).
    simple: bool,
    /// Compare Contents' menu asked for, under its button (window px).
    compare_at: Option<(f32, f32)>,
    accept: Option<Side>,
    apply: bool,
}

/// A menu open over the tab: its overlay, the row chosen, each row's act.
type OpenMenu = (WidgetId, Rc<std::cell::Cell<Option<usize>>>, Vec<MenuAct>);

/// What a merge's menus offer (S15): a chunk's resolutions, and Compare
/// Contents' pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAct {
    /// Take this side, ignore the other.
    Using(usize, Side),
    /// Take this side (a change, or one side of a conflict).
    Accept(usize, Side),
    Ignore(usize, Side),
    /// Merged word by word.
    Auto(usize),
    /// Compare Contents: the left, the result or the right (0, 1, 2) with
    /// the base, or (3) left with right.
    Compare(usize),
}

/// What a chunk's sides have been through: done (taken or ignored), and
/// whether taken (its lines in the result).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Done {
    ours: bool,
    theirs: bool,
    ours_taken: bool,
    theirs_taken: bool,
}

/// What the tab asks of the workbench.
#[derive(Debug, PartialEq, Eq)]
pub enum MergeEffect {
    /// Write `text` to `path` and mark it resolved; then close the tab.
    Apply { path: PathBuf, text: String },
    /// Compare Contents (S15): a diff of two of the versions.
    Compare {
        path: PathBuf,
        old: String,
        new: String,
        old_title: String,
        new_title: String,
    },
}

/// An open merge.
pub struct MergeTab {
    pub container: WidgetId,
    pub path: PathBuf,
    /// The change it's in, if not the files on disk.
    pub(crate) of: Option<crate::conflicts::Kept>,
    /// The left's and the right's titles.
    names: [String; 2],
    left: WidgetId,
    center: WidgetId,
    right: WidgetId,
    dividers: (WidgetId, WidgetId),
    counter: WidgetId,
    sides: Sides,
    chunks: Vec<Chunk>,
    done: Vec<Done>,
    /// Each chunk's lines in the result now, and the result's version
    /// they were found at.
    in_result: Vec<Range<usize>>,
    version: Option<u64>,
    requests: Rc<RefCell<Requests>>,
    /// The panes' scrolls when last synced, and the dividers' inputs then.
    scrolls: (f32, f32, f32),
    /// The one scroll (D-314): wheel and trackpad scrolling from any pane
    /// (px), and the position along the aligned layout (rows, at the
    /// panes' middle).
    sink: Rc<std::cell::Cell<f32>>,
    v: f32,
    shown: Option<[f32; 6]>,
    /// Whether the dividers and tints need setting again (a chunk's state
    /// changed).
    dirty: bool,
    opened: bool,
    counter_text: String,
    /// A menu open over the tab (a chunk's, or Compare Contents'): its
    /// overlay, the answer, and what each row does.
    menu: Option<OpenMenu>,
}

fn tint(c: &Chunk, side: Option<Side>) -> oxide_ui::theme::Token {
    if c.is_conflict() {
        return CONFLICT;
    }
    let r = match side {
        Some(Side::Ours) => &c.ours,
        Some(Side::Theirs) => &c.theirs,
        // The result's tint: the side that changed.
        None if c.kind == ChunkKind::Theirs => &c.theirs,
        None => &c.ours,
    };
    if c.base.is_empty() {
        ADDED
    } else if r.is_empty() {
        DELETED
    } else {
        MODIFIED
    }
}

/// Whether `side` changed chunk `c`.
fn changed(c: &Chunk, side: Side) -> bool {
    match side {
        Side::Ours => c.kind != ChunkKind::Theirs,
        Side::Theirs => c.kind != ChunkKind::Ours,
    }
}

impl Done {
    /// Nothing more to do: a conflict's two sides each taken or ignored;
    /// any other chunk's one.
    fn resolved(self, c: &Chunk) -> bool {
        if c.is_conflict() {
            self.ours && self.theirs
        } else {
            self.ours || self.theirs
        }
    }
}

/// The char offset of line `line` of `text`.
fn line_start(text: &str, line: usize) -> usize {
    text.split_inclusive('\n')
        .take(line)
        .map(|l| l.chars().count())
        .sum()
}

/// Byte range `r` of `text` as chars, `text` starting at char `base`.
fn to_chars(text: &str, base: usize, r: Range<usize>) -> Range<usize> {
    base + text[..r.start].chars().count()..base + text[..r.end].chars().count()
}

/// A stretch of the aligned layout (D-314): each pane's first row and how
/// many it has, starting at `v` along it. A chunk is as long as its
/// longest side; the shorter ones stop at their end.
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

/// The aligned layout: the unchanged stretch before each chunk, the chunk
/// (yours, where it is in the result, theirs), and what's after the last;
/// `counts` the panes' lines.
fn segments(chunks: &[Chunk], in_result: &[Range<usize>], counts: [usize; 3]) -> Vec<Seg> {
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
    for (c, r) in chunks.iter().zip(in_result) {
        let start = [c.ours.start, r.start, c.theirs.start];
        let end = [c.ours.end, r.end, c.theirs.end];
        push(at, start, &mut v);
        push(start, end, &mut v);
        at = end;
    }
    push(at, counts, &mut v);
    out
}

/// Each pane's row (fractional) at position `v` along `segs`.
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

/// The position along `segs` showing row `row` of pane `pane`.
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

impl MergeTab {
    /// A merge of `path` (`rel`: as titled) from its three versions; the
    /// panes' highlighters from `highlight`.
    /// With `auto_apply` (Settings ▸ Diff & Merge, S15), the changes that
    /// don't conflict are taken at once.
    pub fn new(
        tree: &mut WidgetTree,
        path: PathBuf,
        rel: &str,
        sides: Sides,
        names: Option<[String; 2]>,
        highlight: &dyn Fn() -> oxide_editor::Highlighter,
        auto_apply: bool,
    ) -> Self {
        let names = names.unwrap_or_else(|| ["Your version", "Their version"].map(str::to_string));
        let requests: Rc<RefCell<Requests>> = Rc::default();
        if auto_apply {
            requests.borrow_mut().non_conflicting = Some(None);
        }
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
                    "Previous Change  ⇧F7".into(),
                ),
                (
                    oxide_ui::icons::arrow_down().clone(),
                    "Next Change  F7".into(),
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
        // IntelliJ's: non-conflicting changes from the left, both or the
        // right; Resolve Simple Conflicts; Compare Contents.
        let r = requests.clone();
        tree.add_child(
            bar,
            IconBar::new(vec![
                (
                    oxide_ui::icons::apply_not_conflicts_left().clone(),
                    "Apply Non-Conflicting Changes from the Left Side".into(),
                ),
                (
                    oxide_ui::icons::apply_not_conflicts().clone(),
                    "Apply All Non-Conflicting Changes".into(),
                ),
                (
                    oxide_ui::icons::apply_not_conflicts_right().clone(),
                    "Apply Non-Conflicting Changes from the Right Side".into(),
                ),
                (
                    oxide_ui::icons::magic_resolve().clone(),
                    "Resolve Simple Conflicts".into(),
                ),
            ])
            .groups(&[3, 1])
            .on_click(move |_, i| {
                let mut r = r.borrow_mut();
                match i {
                    0 => r.non_conflicting = Some(Some(Side::Ours)),
                    1 => r.non_conflicting = Some(None),
                    2 => r.non_conflicting = Some(Some(Side::Theirs)),
                    _ => r.simple = true,
                }
            }),
        );
        let r = requests.clone();
        tree.add_child(
            bar,
            IconBar::new(vec![(
                oxide_ui::icons::vcs_diff().clone(),
                "Compare Contents".into(),
            )])
            .menu_mark(0)
            .on_click(move |cx, _| {
                let b = cx.bounds();
                r.borrow_mut().compare_at = Some((b.x, b.y + b.h + 2.0));
            }),
        );
        let counter = tree.add_child(bar, Label::new("").color(theme::UI_TEXT_SECONDARY));
        tree.add_child(
            bar,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let button = |tree: &mut WidgetTree, title: &str, f: Box<dyn Fn(&mut Requests)>| {
            let r = requests.clone();
            let mut b = Button::new(title).on_click(move |_| f(&mut r.borrow_mut()));
            if title == "Apply" {
                b = b.default_button();
            }
            tree.add_child(bar, b);
        };
        button(
            tree,
            "Accept Left",
            Box::new(|r| r.accept = Some(Side::Ours)),
        );
        button(
            tree,
            "Accept Right",
            Box::new(|r| r.accept = Some(Side::Theirs)),
        );
        button(tree, "Apply", Box::new(|r| r.apply = true));
        // The titles, over their panes.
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
        for t in [
            format!("{}  \u{b7}  {rel}", names[0]),
            "Result".to_string(),
            names[1].clone(),
        ] {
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
        // One scroll for the three (D-314): their wheel and trackpad
        // scrolling goes to the tab; only the result has a scrollbar.
        let sink: Rc<std::cell::Cell<f32>> = Rc::default();
        let pane = |text: &str, read_only: bool| {
            let mut e = EditorView::new(text, None, highlight());
            e.buffer.set_read_only(read_only);
            e.set_minimap(false);
            e.set_line_backgrounds_in_gutter(true);
            e.set_scroll_sink(Some(sink.clone()));
            if read_only {
                e.set_track(false);
            }
            e
        };
        let left = tree.add_child(body, pane(&sides.ours, true));
        let r = requests.clone();
        let dl = tree.add_child(
            body,
            Divider::new(Some(Arrows {
                side: ArrowSide::Left,
                tip: "Accept",
                ignore: true,
                on_click: Rc::new(move |k, ignore| {
                    r.borrow_mut().chunk.push((k, Side::Ours, ignore));
                }),
            })),
        );
        let center = tree.add_child(body, pane(&sides.base, false));
        let r = requests.clone();
        let dr = tree.add_child(
            body,
            Divider::new(Some(Arrows {
                side: ArrowSide::Right,
                tip: "Accept",
                ignore: true,
                on_click: Rc::new(move |k, ignore| {
                    r.borrow_mut().chunk.push((k, Side::Theirs, ignore));
                }),
            })),
        );
        let right = tree.add_child(body, pane(&sides.theirs, true));
        let chunks = oxide_vcs::merge::chunks(&sides.base, &sides.ours, &sides.theirs);
        let in_result = chunks.iter().map(|c| c.base.clone()).collect();
        Self {
            of: None,
            names,
            container,
            path,
            left,
            center,
            right,
            dividers: (dl, dr),
            counter,
            done: vec![Done::default(); chunks.len()],
            chunks,
            in_result,
            sides,
            version: None,
            requests,
            scrolls: (f32::NAN, f32::NAN, f32::NAN),
            sink,
            v: f32::NAN,
            shown: None,
            dirty: true,
            opened: false,
            counter_text: String::new(),
            menu: None,
        }
    }

    /// The three panes (for the editor settings).
    pub fn panes(&self) -> [WidgetId; 3] {
        [self.left, self.center, self.right]
    }

    /// Next (F7) or previous (⇧F7) unresolved change.
    pub fn go(&mut self, forward: bool) {
        let mut r = self.requests.borrow_mut();
        if forward {
            r.next = true;
        } else {
            r.prev = true;
        }
    }

    /// Chunk `k`'s `side` taken into the result: in place of what's there
    /// (its base lines), or after the other side's lines if they were
    /// taken already (a conflict taking both). One undo step.
    fn take(&mut self, tree: &mut WidgetTree, k: usize, side: Side) {
        let (Some(c), Some(at)) = (self.chunks.get(k), self.in_result.get(k).cloned()) else {
            return;
        };
        let (text, other) = match side {
            Side::Ours => (
                oxide_vcs::merge::slice(&self.sides.ours, &c.ours),
                self.done[k].theirs_taken,
            ),
            Side::Theirs => (
                oxide_vcs::merge::slice(&self.sides.theirs, &c.theirs),
                self.done[k].ours_taken,
            ),
        };
        // The other side taken already shows in the result: add after it.
        let after = other && c.is_conflict();
        let Some(e) = tree.get_mut::<EditorView>(self.center) else {
            return;
        };
        let lines = e.buffer.line_count();
        let len = e.buffer.len_chars();
        let char_at = |line: usize| {
            if line >= lines {
                len
            } else {
                e.buffer.line_col_to_char(line, 0)
            }
        };
        let (start, end) = if after {
            (char_at(at.end), char_at(at.end))
        } else {
            (char_at(at.start), char_at(at.end))
        };
        // At the end of a text without a last newline, the lines need one
        // between them.
        let text = if after && end == len && len > 0 && !e.buffer.text().ends_with('\n') {
            format!("\n{text}")
        } else {
            text
        };
        e.buffer.apply_edits(vec![(start..end, text)], start);
        let f = tree.frame(self.center);
        tree.invalidate(f);
    }

    /// Each frame: apply what was asked, find the chunks in the result
    /// after it changes, keep the panes level, and say when to apply.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<MergeEffect> {
        let asked = std::mem::take(&mut *self.requests.borrow_mut());
        self.locate(tree);
        for (k, side, ignore) in asked.chunk {
            self.resolve(tree, k, side, ignore);
        }
        if let Some(from) = asked.non_conflicting {
            for k in 0..self.chunks.len() {
                let c = &self.chunks[k];
                if !c.is_conflict() && !self.done[k].resolved(c) {
                    let side = if c.kind == ChunkKind::Theirs {
                        Side::Theirs
                    } else {
                        Side::Ours
                    };
                    if from.is_none_or(|f| f == side) {
                        self.resolve(tree, k, side, false);
                    }
                }
            }
        }
        if asked.simple {
            for k in 0..self.chunks.len() {
                if self.chunks[k].is_conflict() && !self.done[k].resolved(&self.chunks[k]) {
                    self.resolve_auto(tree, k);
                }
            }
        }
        if let Some(at) = asked.compare_at {
            self.open_menu(
                tree,
                at,
                vec![
                    ("Compare Left with Base".into(), MenuAct::Compare(0)),
                    ("Compare Result with Base".into(), MenuAct::Compare(1)),
                    ("Compare Right with Base".into(), MenuAct::Compare(2)),
                    ("Compare Left with Right".into(), MenuAct::Compare(3)),
                ],
            );
        }
        // A right-click in a pane: the chunk there's menu (S15).
        for (pane, side) in [
            (self.left, Some(Side::Ours)),
            (self.center, None),
            (self.right, Some(Side::Theirs)),
        ] {
            let Some((at, line)) = tree.get_mut_quiet::<EditorView>(pane).and_then(|e| {
                let at = e.take_context_menu()?;
                Some((at, e.buffer.char_to_line_col(e.buffer.caret()).0))
            }) else {
                continue;
            };
            if let Some(k) = self.chunk_at(line, side) {
                let rows = self.chunk_menu(k);
                if !rows.is_empty() {
                    self.open_menu(tree, at, rows);
                }
            }
        }
        if let Some(e) = self.run_menu(tree) {
            return Some(e);
        }
        if let Some(side) = asked.accept {
            let text = match side {
                Side::Ours => self.sides.ours.clone(),
                Side::Theirs => self.sides.theirs.clone(),
            };
            return Some(MergeEffect::Apply {
                path: self.path.clone(),
                text,
            });
        }
        if asked.apply {
            let text = tree
                .get_mut_quiet::<EditorView>(self.center)
                .map(|e| e.buffer.text())
                .unwrap_or_default();
            return Some(MergeEffect::Apply {
                path: self.path.clone(),
                text,
            });
        }
        self.locate(tree);
        if self.dirty {
            self.dirty = false;
            self.paint_tints(tree);
            self.shown = None;
        }
        if !self.opened {
            self.opened = true;
            if let Some(k) = self.unresolved().next() {
                self.navigate(tree, k);
            }
        } else if (asked.next || asked.prev)
            && let Some(k) = self.step(tree, asked.next)
        {
            self.navigate(tree, k);
        }
        self.update_counter(tree);
        self.sync_scrolls(tree);
        None
    }

    /// The unresolved chunk at `line` of a pane (`None`: the result).
    fn chunk_at(&self, line: usize, side: Option<Side>) -> Option<usize> {
        self.unresolved().find(|&k| {
            let r = match side {
                Some(Side::Ours) => &self.chunks[k].ours,
                Some(Side::Theirs) => &self.chunks[k].theirs,
                None => &self.in_result[k],
            };
            r.contains(&line) || (r.is_empty() && r.start == line)
        })
    }

    /// A chunk's menu (S15, IntelliJ's in the result): Resolve using Left
    /// or Right and Resolve Automatically for a conflict; Accept or Ignore
    /// a side's change.
    fn chunk_menu(&self, k: usize) -> Vec<(String, MenuAct)> {
        let (c, d) = (&self.chunks[k], self.done[k]);
        let mut rows = Vec::new();
        if c.is_conflict() {
            if !d.ours && !d.theirs {
                rows.push(("Resolve using Left".into(), MenuAct::Using(k, Side::Ours)));
                rows.push((
                    "Resolve using Right".into(),
                    MenuAct::Using(k, Side::Theirs),
                ));
                if self.simple_text(k).is_some() {
                    rows.push(("Resolve Automatically".into(), MenuAct::Auto(k)));
                }
            }
            for (side, name) in [(Side::Ours, "Left"), (Side::Theirs, "Right")] {
                let done = if side == Side::Ours { d.ours } else { d.theirs };
                if !done {
                    rows.push((format!("Accept {name}"), MenuAct::Accept(k, side)));
                    rows.push((format!("Ignore {name}"), MenuAct::Ignore(k, side)));
                }
            }
        } else {
            let side = if c.kind == ChunkKind::Theirs {
                Side::Theirs
            } else {
                Side::Ours
            };
            let name = if side == Side::Ours { "Left" } else { "Right" };
            rows.push((format!("Accept {name}"), MenuAct::Accept(k, side)));
            rows.push((format!("Ignore {name}"), MenuAct::Ignore(k, side)));
        }
        rows
    }

    fn open_menu(&mut self, tree: &mut WidgetTree, at: (f32, f32), rows: Vec<(String, MenuAct)>) {
        if let Some((o, _, _)) = self.menu.take() {
            tree.close_overlay(o);
        }
        let entries = rows
            .iter()
            .enumerate()
            .map(|(i, (t, _))| oxide_ui::kit::widgets::MenuRow::new(t.clone(), i).into())
            .collect();
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let o = oxide_ui::kit::widgets::ContextMenu::show(tree, entries, at, chosen.clone());
        self.menu = Some((o, chosen, rows.into_iter().map(|(_, a)| a).collect()));
    }

    /// A menu's row chosen: done.
    fn run_menu(&mut self, tree: &mut WidgetTree) -> Option<MergeEffect> {
        let (o, chosen, acts) = self.menu.take()?;
        let Some(i) = chosen.get() else {
            if tree.is_overlay(o) {
                self.menu = Some((o, chosen, acts));
            }
            return None;
        };
        tree.close_overlay(o);
        match *acts.get(i)? {
            MenuAct::Using(k, side) => {
                let other = if side == Side::Ours {
                    Side::Theirs
                } else {
                    Side::Ours
                };
                self.resolve(tree, k, side, false);
                self.resolve(tree, k, other, true);
            }
            MenuAct::Accept(k, side) => self.resolve(tree, k, side, false),
            MenuAct::Ignore(k, side) => self.resolve(tree, k, side, true),
            MenuAct::Auto(k) => self.resolve_auto(tree, k),
            MenuAct::Compare(which) => return Some(self.compare(tree, which)),
        }
        None
    }

    /// One side accepted whole, and applied (tests).
    #[cfg(test)]
    pub fn apply_for_tests(&self, side: Side) {
        let mut r = self.requests.borrow_mut();
        r.accept = Some(side);
        r.apply = true;
    }

    /// Compare Contents: which pair, as a diff.
    fn compare(&self, tree: &mut WidgetTree, which: usize) -> MergeEffect {
        let result = tree
            .get_mut_quiet::<EditorView>(self.center)
            .map(|e| e.buffer.text())
            .unwrap_or_default();
        let s = &self.sides;
        let [ours, theirs] = [&*self.names[0], &*self.names[1]];
        let (old, new, ot, nt) = match which {
            0 => (&s.base, &s.ours, "Base", ours),
            1 => (&s.base, &result, "Base", "Result"),
            2 => (&s.base, &s.theirs, "Base", theirs),
            _ => (&s.ours, &s.theirs, ours, theirs),
        };
        MergeEffect::Compare {
            path: self.path.clone(),
            old: old.clone(),
            new: new.clone(),
            old_title: ot.into(),
            new_title: nt.into(),
        }
    }

    /// A conflict merged word by word (Resolve Simple Conflicts), if it
    /// can be.
    fn simple_text(&self, k: usize) -> Option<String> {
        let c = &self.chunks[k];
        let slice = oxide_vcs::merge::slice;
        oxide_vcs::merge::resolve_simple(
            &slice(&self.sides.base, &c.base),
            &slice(&self.sides.ours, &c.ours),
            &slice(&self.sides.theirs, &c.theirs),
        )
    }

    /// Resolve Automatically: the conflict's lines in the result become
    /// its word-by-word merge, both sides done. One undo step.
    fn resolve_auto(&mut self, tree: &mut WidgetTree, k: usize) {
        let Some(text) = self.simple_text(k) else {
            return;
        };
        let d = self.done[k];
        if d.ours || d.theirs {
            return;
        }
        let at = self.in_result[k].clone();
        let Some(e) = tree.get_mut::<EditorView>(self.center) else {
            return;
        };
        let (lines, len) = (e.buffer.line_count(), e.buffer.len_chars());
        let char_at = |line: usize| {
            if line >= lines {
                len
            } else {
                e.buffer.line_col_to_char(line, 0)
            }
        };
        let (start, end) = (char_at(at.start), char_at(at.end));
        e.buffer.apply_edits(vec![(start..end, text)], start);
        let f = tree.frame(self.center);
        tree.invalidate(f);
        self.locate(tree);
        self.done[k] = Done {
            ours: true,
            theirs: true,
            ours_taken: true,
            theirs_taken: true,
        };
        self.dirty = true;
    }

    /// A chunk's side taken or ignored.
    fn resolve(&mut self, tree: &mut WidgetTree, k: usize, side: Side, ignore: bool) {
        let Some(c) = self.chunks.get(k) else { return };
        if self.done[k].resolved(c) || !changed(c, side) {
            return;
        }
        let already = match side {
            Side::Ours => self.done[k].ours,
            Side::Theirs => self.done[k].theirs,
        };
        if already {
            return;
        }
        if !ignore {
            self.take(tree, k, side);
            self.locate(tree);
        }
        let d = &mut self.done[k];
        match side {
            Side::Ours => (d.ours, d.ours_taken) = (true, !ignore),
            Side::Theirs => (d.theirs, d.theirs_taken) = (true, !ignore),
        }
        self.dirty = true;
    }

    /// Find each chunk in the result as it is now (after an edit).
    fn locate(&mut self, tree: &mut WidgetTree) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(self.center) else {
            return;
        };
        let version = e.buffer.version();
        if self.version == Some(version) {
            return;
        }
        self.version = Some(version);
        let text = e.buffer.text();
        let changes = oxide_vcs::line_changes(&self.sides.base, &text);
        self.in_result = self
            .chunks
            .iter()
            .map(|c| oxide_vcs::merge::side_range(&changes, &c.base))
            .collect();
        self.dirty = true;
    }

    fn unresolved(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.chunks.len()).filter(|&k| !self.done[k].resolved(&self.chunks[k]))
    }

    /// The next or previous unresolved chunk from the result's caret.
    fn step(&self, tree: &mut WidgetTree, forward: bool) -> Option<usize> {
        let line = tree
            .get_mut_quiet::<EditorView>(self.center)
            .map_or(0, |e| e.buffer.char_to_line_col(e.buffer.caret()).0);
        let mut open: Vec<usize> = self.unresolved().collect();
        if !forward {
            open.reverse();
        }
        open.into_iter().find(|&k| {
            let s = self.in_result[k].start;
            if forward { s > line } else { s < line }
        })
    }

    fn navigate(&self, tree: &mut WidgetTree, k: usize) {
        let line = self.in_result[k].start;
        if let Some(e) = tree.get_mut::<EditorView>(self.center) {
            e.go_to(line as u32, 0);
        }
    }

    /// "2 changes · 1 conflict", or that all are done.
    fn update_counter(&mut self, tree: &mut WidgetTree) {
        let (mut changes, mut conflicts) = (0, 0);
        for k in self.unresolved() {
            if self.chunks[k].is_conflict() {
                conflicts += 1;
            } else {
                changes += 1;
            }
        }
        let plural = |n: usize, one: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {one}s")
            }
        };
        let text = match (changes, conflicts) {
            (0, 0) => "All changes have been processed".to_string(),
            (c, 0) => plural(c, "change"),
            (0, f) => plural(f, "conflict"),
            (c, f) => format!("{} \u{b7} {}", plural(c, "change"), plural(f, "conflict")),
        };
        if text != self.counter_text {
            self.counter_text = text.clone();
            if let Some(l) = tree.get_mut::<Label>(self.counter) {
                l.set_text(text);
            }
        }
    }

    /// Each pane's tints and scrollbar marks: a side's changes while
    /// they're open, the result's unresolved chunks.
    fn paint_tints(&mut self, tree: &mut WidgetTree) {
        let result = tree
            .get_mut_quiet::<EditorView>(self.center)
            .map(|e| e.buffer.text())
            .unwrap_or_default();
        for (pane, side) in [
            (self.left, Some(Side::Ours)),
            (self.center, None),
            (self.right, Some(Side::Theirs)),
        ] {
            let mut lines = Vec::new();
            let mut chars = Vec::new();
            let mut marks = Vec::new();
            for (k, c) in self.chunks.iter().enumerate() {
                let done = self.done[k];
                let r = match side {
                    Some(Side::Ours)
                        if changed(c, Side::Ours) && !done.ours && !done.resolved(c) =>
                    {
                        c.ours.clone()
                    }
                    Some(Side::Theirs)
                        if changed(c, Side::Theirs) && !done.theirs && !done.resolved(c) =>
                    {
                        c.theirs.clone()
                    }
                    None if !done.resolved(c) => self.in_result[k].clone(),
                    _ => continue,
                };
                lines.push((r.clone(), tint(c, side).into()));
                // What changed within the lines (D-313): a side's words
                // against the base; in the result, the words a side would
                // change.
                let word = if c.is_conflict() {
                    CONFLICT_WORD
                } else {
                    MODIFIED_WORD
                };
                let slice = oxide_vcs::merge::slice;
                let base = slice(&self.sides.base, &c.base);
                let here = match side {
                    Some(Side::Ours) => slice(&self.sides.ours, &c.ours),
                    Some(Side::Theirs) => slice(&self.sides.theirs, &c.theirs),
                    None => slice(&result, &r),
                };
                if !base.is_empty() && !here.is_empty() {
                    let start = line_start(
                        match side {
                            Some(Side::Ours) => &self.sides.ours,
                            Some(Side::Theirs) => &self.sides.theirs,
                            None => &result,
                        },
                        r.start,
                    );
                    let mut ranges = Vec::new();
                    match side {
                        Some(_) => ranges.extend(oxide_vcs::word_changes(&base, &here).1),
                        None => {
                            // The result against each side that changed it.
                            for (s, text, range) in [
                                (Side::Ours, &self.sides.ours, &c.ours),
                                (Side::Theirs, &self.sides.theirs, &c.theirs),
                            ] {
                                if changed(c, s) {
                                    let other = slice(text, range);
                                    if !other.is_empty() {
                                        ranges.extend(oxide_vcs::word_changes(&here, &other).0);
                                    }
                                }
                            }
                        }
                    }
                    for w in ranges {
                        if !here[w.clone()].trim().is_empty() {
                            chars.push((to_chars(&here, start, w), word.into()));
                        }
                    }
                }
                let stripe = if c.is_conflict() {
                    STRIPE_CONFLICT
                } else {
                    STRIPE_CHANGE
                };
                marks.push((r.start..r.end.max(r.start + 1), stripe.into()));
            }
            let Some(e) = tree.get_mut_quiet::<EditorView>(pane) else {
                continue;
            };
            let mut rects = Vec::new();
            if e.set_backgrounds(lines, chars) {
                rects.push(tree.frame(pane));
            }
            if let Some(r) = tree
                .get_mut_quiet::<EditorView>(pane)
                .and_then(|e| e.set_stripe_marks(marks))
            {
                rects.push(r);
            }
            for r in rects {
                tree.invalidate(r);
            }
        }
    }

    /// Keep the panes level: the one that moved leads (by its middle line),
    /// the others follow through the chunks; then the dividers.
    fn sync_scrolls(&mut self, tree: &mut WidgetTree) {
        let scroll = |tree: &mut WidgetTree, w| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0.0, |e| e.scroll_y)
        };
        let line_h = tree
            .get_mut_quiet::<EditorView>(self.center)
            .map_or(oxide_editor::LINE_HEIGHT, |e| e.line_height());
        let half = (tree.frame(self.center).h / line_h / 2.0).max(0.0);
        let (l, c, r) = (
            scroll(tree, self.left),
            scroll(tree, self.center),
            scroll(tree, self.right),
        );
        // One position along the aligned layout (D-314), as the diff's
        // (D-300): moved by wheel and trackpad from any pane (the sink),
        // else taken from a pane moved another way (the result's
        // scrollbar, keys, going to a change).
        let counts = [self.left, self.center, self.right].map(|w| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0, |e| e.buffer.line_count())
        });
        let segs = segments(&self.chunks, &self.in_result, counts);
        let (pl, pc, pr) = self.scrolls;
        let dy = self.sink.replace(0.0);
        if self.v.is_nan() {
            self.v = v_of(&segs, c / line_h + half, 1);
        } else if dy != 0.0 {
            self.v += dy / line_h;
        } else if c != pc {
            self.v = v_of(&segs, c / line_h + half, 1);
        } else if l != pl {
            self.v = v_of(&segs, l / line_h + half, 0);
        } else if r != pr {
            self.v = v_of(&segs, r / line_h + half, 2);
        }
        let end = segs.last().map_or(0.0, |g| g.v + g.len());
        self.v = self.v.clamp(half.min(end), end.max(half));
        let rows = rows_at(&segs, self.v);
        let to = |tree: &mut WidgetTree, w: WidgetId, line: f32| {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(w) {
                let before = e.scroll_y;
                e.set_scroll_y((line - half) * line_h);
                if e.scroll_y != before {
                    let f = tree.frame(w);
                    tree.invalidate(f);
                }
            }
        };
        for (w, row) in [self.left, self.center, self.right].into_iter().zip(rows) {
            to(tree, w, row);
        }
        let (l, c, r) = (
            scroll(tree, self.left),
            scroll(tree, self.center),
            scroll(tree, self.right),
        );
        self.scrolls = (l, c, r);
        let (lt, ct, rt) = (
            tree.frame(self.left).y,
            tree.frame(self.center).y,
            tree.frame(self.right).y,
        );
        let shown = Some([l, c, r, lt, ct, rt]);
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        let y = |tree: &mut WidgetTree, w, line: usize| y_of(tree, w, line as f32, line_h);
        let mut left_bands: Vec<Band> = Vec::new();
        let mut right_bands: Vec<Band> = Vec::new();
        for (k, ch) in self.chunks.iter().enumerate() {
            let done = self.done[k];
            let open = !done.resolved(ch);
            let at = self.in_result[k].clone();
            if changed(ch, Side::Ours) && !done.ours && open {
                left_bands.push((
                    y(tree, self.left, ch.ours.start),
                    y(tree, self.left, ch.ours.end),
                    y(tree, self.center, at.start),
                    y(tree, self.center, at.end),
                    tint(ch, Some(Side::Ours)).get(),
                    true,
                ));
            } else {
                left_bands.push((0.0, 0.0, 0.0, 0.0, Color::rgba(0.0, 0.0, 0.0, 0.0), false));
            }
            if changed(ch, Side::Theirs) && !done.theirs && open {
                right_bands.push((
                    y(tree, self.center, at.start),
                    y(tree, self.center, at.end),
                    y(tree, self.right, ch.theirs.start),
                    y(tree, self.right, ch.theirs.end),
                    tint(ch, Some(Side::Theirs)).get(),
                    true,
                ));
            } else {
                right_bands.push((0.0, 0.0, 0.0, 0.0, Color::rgba(0.0, 0.0, 0.0, 0.0), false));
            }
        }
        for (d, bands, a, b) in [
            (self.dividers.0, left_bands, (l, lt), (c, ct)),
            (self.dividers.1, right_bands, (c, ct), (r, rt)),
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

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\n";
    // Yours changes b; both change d (a conflict); theirs changes f.
    const OURS: &str = "a\nB\nc\nD1\ne\nf\ng\n";
    const THEIRS: &str = "a\nb\nc\nD2\ne\nF\ng\n";

    fn tab() -> (WidgetTree, MergeTab) {
        let mut tree = WidgetTree::new();
        let sides = Sides {
            base: BASE.into(),
            ours: OURS.into(),
            theirs: THEIRS.into(),
        };
        let mut t = MergeTab::new(
            &mut tree,
            PathBuf::from("/p/f.txt"),
            "f.txt",
            sides,
            None,
            &|| Box::new(|_| Vec::new()),
            false,
        );
        assert_eq!(t.sync(&mut tree), None);
        (tree, t)
    }

    /// From one side only, Resolve Simple Conflicts, a chunk's menu
    /// (S15), auto-apply and Compare Contents.
    #[test]
    fn one_sides_changes_simple_conflicts_and_the_chunk_menu() {
        let (mut tree, mut t) = tab();
        // Theirs' only: F; yours' B stays out.
        ask(&t, |r| r.non_conflicting = Some(Some(Side::Theirs)));
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "a\nb\nc\nd\ne\nF\ng\n");
        // The conflict (D1 against D2, the same word) isn't simple.
        ask(&t, |r| r.simple = true);
        t.sync(&mut tree);
        assert_eq!(t.counter_text, "1 change \u{b7} 1 conflict");
        // Its menu: Resolve using Left takes D1 and ignores D2.
        let k = t.chunks.iter().position(Chunk::is_conflict).unwrap();
        let rows = t.chunk_menu(k);
        assert_eq!(
            rows[0],
            (
                "Resolve using Left".to_string(),
                MenuAct::Using(k, Side::Ours)
            )
        );
        assert!(
            !rows.iter().any(|(_, a)| *a == MenuAct::Auto(k)),
            "not simple"
        );
        t.open_menu(&mut tree, (0.0, 0.0), rows);
        t.menu.as_ref().unwrap().1.set(Some(0));
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "a\nb\nc\nD1\ne\nF\ng\n");
        assert_eq!(t.counter_text, "1 change");
        // Compare Contents: right with base.
        t.open_menu(
            &mut tree,
            (0.0, 0.0),
            vec![("x".into(), MenuAct::Compare(2))],
        );
        t.menu.as_ref().unwrap().1.set(Some(0));
        assert!(matches!(
            t.sync(&mut tree),
            Some(MergeEffect::Compare { ref old, ref new, .. }) if old == BASE && new == THEIRS
        ));
        // A simple conflict, resolved at once; auto-apply takes the rest.
        let mut tree = WidgetTree::new();
        let sides = Sides {
            base: "a\nf(x, y)\nz\n".into(),
            ours: "A\ng(x, y)\nz\n".into(),
            theirs: "a\nf(x, w)\nz\n".into(),
        };
        let mut t = MergeTab::new(
            &mut tree,
            PathBuf::from("/p/f.txt"),
            "f.txt",
            sides,
            None,
            &|| Box::new(|_| Vec::new()),
            true,
        );
        t.sync(&mut tree);
        ask(&t, |r| r.simple = true);
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "A\ng(x, w)\nz\n");
        assert_eq!(t.counter_text, "All changes have been processed");
    }

    fn result(tree: &mut WidgetTree, t: &MergeTab) -> String {
        tree.get_mut_quiet::<EditorView>(t.center)
            .unwrap()
            .buffer
            .text()
    }

    fn ask(t: &MergeTab, f: impl FnOnce(&mut Requests)) {
        f(&mut t.requests.borrow_mut());
    }

    #[test]
    fn non_conflicting_changes_go_in_and_the_counter_follows() {
        let (mut tree, mut t) = tab();
        assert_eq!(t.counter_text, "2 changes \u{b7} 1 conflict");
        assert_eq!(result(&mut tree, &t), BASE, "the result starts as the base");
        ask(&t, |r| r.non_conflicting = Some(None));
        assert_eq!(t.sync(&mut tree), None);
        assert_eq!(result(&mut tree, &t), "a\nB\nc\nd\ne\nF\ng\n");
        assert_eq!(t.counter_text, "1 conflict");
    }

    #[test]
    fn a_conflict_takes_both_sides_or_one() {
        let (mut tree, mut t) = tab();
        // Both, yours first.
        ask(&t, |r| {
            r.chunk.push((1, Side::Ours, false));
            r.chunk.push((1, Side::Theirs, false));
        });
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "a\nb\nc\nD1\nD2\ne\nf\ng\n");
        assert_eq!(t.counter_text, "2 changes");
        // A side twice does nothing more.
        ask(&t, |r| r.chunk.push((1, Side::Ours, false)));
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "a\nb\nc\nD1\nD2\ne\nf\ng\n");

        let (mut tree, mut t) = tab();
        // Theirs, yours ignored.
        ask(&t, |r| {
            r.chunk.push((1, Side::Ours, true));
            r.chunk.push((1, Side::Theirs, false));
        });
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "a\nb\nc\nD2\ne\nf\ng\n");
        // A side that didn't change a chunk can't take it.
        ask(&t, |r| r.chunk.push((0, Side::Theirs, false)));
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "a\nb\nc\nD2\ne\nf\ng\n");
        assert_eq!(t.counter_text, "2 changes");
    }

    #[test]
    fn chunks_stay_put_while_the_result_is_edited() {
        let (mut tree, mut t) = tab();
        // Two lines typed at the top: theirs' f still lands on f.
        tree.get_mut::<EditorView>(t.center)
            .unwrap()
            .buffer
            .apply_edits(vec![(0..0, "x\ny\n".into())], 0);
        ask(&t, |r| r.chunk.push((2, Side::Theirs, false)));
        t.sync(&mut tree);
        assert_eq!(result(&mut tree, &t), "x\ny\na\nb\nc\nd\ne\nF\ng\n");
        assert_eq!(t.in_result[2], 7..8);
    }

    #[test]
    fn apply_hands_back_the_result_and_accept_a_side() {
        let (mut tree, mut t) = tab();
        ask(&t, |r| r.chunk.push((0, Side::Ours, false)));
        t.sync(&mut tree);
        ask(&t, |r| r.apply = true);
        assert_eq!(
            t.sync(&mut tree),
            Some(MergeEffect::Apply {
                path: PathBuf::from("/p/f.txt"),
                text: "a\nB\nc\nd\ne\nf\ng\n".into()
            })
        );
        ask(&t, |r| r.accept = Some(Side::Theirs));
        assert_eq!(
            t.sync(&mut tree),
            Some(MergeEffect::Apply {
                path: PathBuf::from("/p/f.txt"),
                text: THEIRS.into()
            })
        );
    }

    /// Words that changed within a chunk are brighter (D-313): in yours
    /// and theirs against the base, and in the result where a side would
    /// change it.
    #[test]
    fn changed_words_are_highlighted() {
        let mut tree = WidgetTree::new();
        let sides = Sides {
            base: "a\nlet x = 1;\nz\n".into(),
            ours: "a\nlet x = 2;\nz\n".into(),
            theirs: "a\nlet y = 1;\nz\n".into(),
        };
        let mut t = MergeTab::new(
            &mut tree,
            PathBuf::from("/p/f.rs"),
            "f.rs",
            sides,
            None,
            &|| Box::new(|_| Vec::new()),
            false,
        );
        t.sync(&mut tree);
        let words = |tree: &mut WidgetTree, w| -> Vec<Range<usize>> {
            tree.get_mut_quiet::<EditorView>(w)
                .unwrap()
                .backgrounds()
                .1
                .iter()
                .map(|(r, _)| r.clone())
                .collect()
        };
        // "let x = 2;" starts at char 2: `2` is char 10, `y` char 6.
        assert_eq!(words(&mut tree, t.left), std::slice::from_ref(&(10..11)));
        assert_eq!(words(&mut tree, t.right), std::slice::from_ref(&(6..7)));
        let mut center = words(&mut tree, t.center);
        center.sort_by_key(|r| r.start);
        assert_eq!(center, [6..7, 10..11], "x and 1, which the sides change");
        // Taken: no highlights left for that chunk.
        t.requests
            .borrow_mut()
            .chunk
            .extend([(0, Side::Ours, false), (0, Side::Theirs, true)]);
        t.sync(&mut tree);
        assert!(words(&mut tree, t.left).is_empty() && words(&mut tree, t.center).is_empty());
    }

    /// The aligned layout (D-314): a chunk as long as its longest side,
    /// the shorter panes waiting at its end; positions and rows round-trip.
    #[test]
    fn one_scroll_waits_for_the_longer_side() {
        // Yours changes line 2 (one line); theirs makes it three.
        let c = Chunk {
            base: 2..3,
            ours: 2..3,
            theirs: 2..5,
            kind: ChunkKind::Conflict,
        };
        let at = 2..3;
        let segs = segments(
            std::slice::from_ref(&c),
            std::slice::from_ref(&at),
            [10, 10, 12],
        );
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[1].len(), 3.0, "as long as theirs");
        // Halfway through the chunk's stretch: yours and the result have
        // stopped at its end; theirs is still in it.
        assert_eq!(rows_at(&segs, 4.5), [3.0, 3.0, 4.5]);
        // After it, all go on together, theirs two lines further.
        assert_eq!(rows_at(&segs, 6.0), [4.0, 4.0, 6.0]);
        assert_eq!(v_of(&segs, 6.0, 2), 6.0);
        assert_eq!(v_of(&segs, 4.0, 0), 6.0);
        assert_eq!(rows_at(&segs, 1.0), [1.0; 3]);
    }
}
