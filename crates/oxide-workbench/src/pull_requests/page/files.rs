//! The page's Files changed tab (D-1150), as GitHub's: the files as a tree
//! at the left (filtered by name), and at the right each file's card, its
//! header (fold, path, copy, +/− and the blocks, Viewed, more) over its
//! hunks as one unified diff with both line numbers, coloured as code
//! with the words that changed brighter. The header of the file you're
//! reading stays at the top while you scroll through it.
//!
//! A line's `+` (or a drag down the `+`s) opens a comment box under it:
//! Add single comment, or Start a review (the comments kept until Finish
//! Your Review submits them). Threads and kept comments show under their
//! lines. A hunk's `@@` row shows more of the file above it (and the last
//! row below it), 20 lines a click, read from the pull request's head.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{LengthPercentageAuto, Position};
use oxide_ui::kit::widgets::{SearchField, Toggle};
use oxide_ui::tree::TreeView;
use oxide_vcs::{FileStatus, StatusKind};

use super::*;
use crate::github::NewComment;
use crate::pr_files::{ChangedFile, Hunk, Kind, Line, parse_patch};

/// A diff row's height.
pub const ROW: f32 = 20.0;
/// A file's header's height (and the sticky one's).
pub const HEAD: f32 = 40.0;
/// The cards' (and the sticky header's) corner radius.
const CORNER: f32 = 6.0;
/// The tree's column.
const TREE_W: f32 = 280.0;
/// Lines shown per click on a hunk's `@@` row.
const STEP: u32 = 20;

/// The line (or lines) a comment is being written on: the file, the
/// side, the first line and the last (the same for one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineTarget {
    pub path: String,
    pub side: String,
    pub start: u32,
    pub line: u32,
}

/// What the Files changed tab's own controls ask.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesAsk {
    /// A file folded, or unfolded.
    Fold(String),
    /// A file marked viewed (folded with it), or not.
    Viewed(String, bool),
    /// The tree's file: its card scrolled to the top.
    Jump(String),
    /// The filter changed.
    Filter(String),
    /// The comment box opened on lines, or closed.
    Comment(Option<LineTarget>),
    /// The comment box's text kept for the review.
    Keep,
    /// A kept comment taken back.
    Drop(usize),
    /// Insert a suggestion of the lines commented on.
    Suggest,
    /// More of a file around hunk `n` (the number of hunks: below the
    /// last).
    Expand(String, usize),
    /// The review was submitted: the kept comments went with it.
    Submitted,
}

/// A row of a file's diff: a hunk's `@@` row (lines hidden above it, or
/// below the last for the end's), or a line with the bytes that changed
/// within it.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Gap {
        hunk: usize,
        header: String,
        hidden: Option<u32>,
    },
    Line(Line, Vec<Range<usize>>),
}

type Spans = Vec<(Range<usize>, SpanStyle)>;

/// A file's rows and their colours (worked out when first drawn), kept
/// across the page's rebuilds while the rows stay the same.
struct Shown {
    rows: Rc<Vec<Row>>,
    styles: Rc<RefCell<Option<Rc<Vec<Spans>>>>>,
}

/// The tab's state, kept across rebuilds.
#[derive(Default)]
pub struct FilesState {
    /// The files (`None`: not read yet), and whether they've been asked
    /// for (again, after a push).
    pub files: Option<Vec<ChangedFile>>,
    pub asked: bool,
    folded: HashSet<String>,
    filter: String,
    pub commenting: Option<LineTarget>,
    pub line_text: Rc<RefCell<String>>,
    pub line_field: Option<WidgetId>,
    /// The comment box to focus once it's laid out.
    pub focus_later: Option<WidgetId>,
    /// Comments kept for the review.
    pub pending: Vec<NewComment>,
    /// Lines shown around hunks: (file, hunk) → how many.
    expanded: HashMap<(String, usize), u32>,
    /// Files' new versions, by line, once read (for showing more).
    texts: HashMap<String, Rc<Vec<String>>>,
    reading: HashSet<String>,
    shown: HashMap<String, Shown>,
    pub ui: Option<FilesUi>,
}

/// The tab's lasting widgets: the area (shown instead of the page's
/// column), its top (header and tabs, rebuilt), the tree and its filter,
/// the files' scroll view and document, and the sticky header.
pub struct FilesUi {
    pub area: WidgetId,
    top: WidgetId,
    tree: WidgetId,
    scroll: WidgetId,
    doc: WidgetId,
    /// The sticky header's holder (clipping), with the page's color
    /// behind its top half, so the card under it doesn't show past its
    /// top corners.
    sticky: WidgetId,
    /// The sticky header itself, in its holder: its bottom runs past the
    /// holder (clipped, so its bottom corners are square) except as its
    /// card ends, where it ends with the card, its corners the card's.
    sticky_head: WidgetId,
    /// Its bottom edge, drawn by the holder (the header's own is clipped
    /// off), inset as the card's corners curve in under it.
    sticky_edge: WidgetId,
    /// How far the header runs past the holder, and the edge's inset.
    sticky_end: (f32, f32),
    /// The tree's nodes' files (none for a folder).
    nodes: Rc<RefCell<Vec<Option<String>>>>,
    tree_key: Option<Vec<String>>,
    /// The files in the tree's order (folders first, then by name), which
    /// the cards follow, so scrolling them walks the tree down.
    order: Rc<std::collections::HashMap<String, usize>>,
    /// Each file's card, in order.
    cards: Vec<(String, WidgetId)>,
    /// What the sticky header shows: the file, viewed, folded.
    sticky_shows: Option<(String, bool)>,
    /// How far the card's end has pushed it up (≤ 0).
    sticky_shift: f32,
    seen_offset: Option<f32>,
    current: Option<String>,
}

impl FilesState {
    /// The files' area under the page's host: hidden until the tab is
    /// chosen.
    pub fn area(
        &mut self,
        tree: &mut WidgetTree,
        host: WidgetId,
        shared: &Rc<RefCell<Shared>>,
        n: u64,
    ) {
        // The tab's width, centred: the page's column widens to it as the
        // tab opens (`Page::widen`).
        let area = tree.add_child(
            host,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Dimension::length(0.0),
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::auto(),
                    right: LengthPercentageAuto::auto(),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        tree.set_hidden(area, true);
        // The page's header and tabs, where the other tabs have them.
        let top = tree.add_child(
            area,
            Panel::new(Style {
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(PAGE_PAD),
                    right: LengthPercentage::length(PAGE_PAD),
                    top: LengthPercentage::length(24.0),
                    bottom: LengthPercentage::length(16.0),
                },
                ..column_style(16.0)
            }),
        );
        let body = tree.add_child(
            area,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_grow: 1.0,
                flex_basis: Dimension::length(0.0),
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                gap: Size {
                    width: LengthPercentage::length(16.0),
                    height: LengthPercentage::length(0.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(PAGE_PAD),
                    right: LengthPercentage::length(0.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(0.0),
                },
                ..Default::default()
            }),
        );
        // The tree, under its filter.
        let side = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::length(TREE_W),
                    height: Dimension::auto(),
                },
                gap: Size {
                    width: LengthPercentage::length(0.0),
                    height: LengthPercentage::length(8.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(0.0),
                    right: LengthPercentage::length(0.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(16.0),
                },
                ..Default::default()
            }),
        );
        // The filter and the tree in one bordered panel, the filter a
        // bare field as tall as the files' headers, beside them.
        let side = tree.add_child(
            side,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                // Off the border: the tree scrolls by blitting its rect,
                // which mustn't hold the border (it was copied along).
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(1.0),
                    right: LengthPercentage::length(1.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(1.0),
                },
                ..Default::default()
            })
            .background(theme::SHELL)
            .border(1.0, theme::BORDER)
            .island(CORNER, theme::BG),
        );
        let s = shared.clone();
        tree.add_child(
            side,
            SearchField::new("Filter files\u{2026}")
                .bare()
                .sized(HEAD - 1.0, 0.0)
                .on_change(move |_, text| {
                    s.borrow_mut().asks.push(PrAsk::Page(
                        n,
                        PageAsk::Files(FilesAsk::Filter(text.to_string())),
                    ))
                }),
        );
        tree.add_child(side, Hairline(theme::BORDER.into()));
        let nodes: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let (s, nd) = (shared.clone(), nodes.clone());
        let mut view = TreeView::new(
            crate::log::changes_tree(&pr_root(), &[], &|_| oxide_ui::icons::folder().clone()).tree,
        )
        .expanding()
        .on_select(move |_, node| {
            if let Some(Some(path)) = nd.borrow().get(node as usize) {
                s.borrow_mut()
                    .asks
                    .push(PrAsk::Page(n, PageAsk::Files(FilesAsk::Jump(path.clone()))));
            }
        });
        view.set_hide_root(true);
        // Room at the start and the end, scrolled with the rows.
        view.set_inset_top(6.0);
        view.set_trailing_space(6.0);
        let tree_id = tree.add_child(side, view);
        // The files, the header of the one at the top laid over them.
        let col = tree.add_child(
            body,
            // Clipping: the sticky header pushed up goes out of sight.
            Panel::new(Style {
                position: Position::Relative,
                ..grow(column_style(0.0))
            })
            .clipping(),
        );
        let scroll = tree.add_child(col, ScrollView::new().pinned_top(HEAD));
        let doc = tree.add_child(
            scroll,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                gap: Size {
                    width: LengthPercentage::length(0.0),
                    height: LengthPercentage::length(16.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(0.0),
                    right: LengthPercentage::length(PAGE_PAD),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(48.0),
                },
                ..Default::default()
            }),
        );
        let sticky = tree.add_child(
            col,
            Panel::new(Style {
                position: Position::Absolute,
                inset: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(PAGE_PAD),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::auto(),
                },
                size: Size {
                    width: Dimension::auto(),
                    height: Dimension::length(HEAD),
                },
                flex_direction: FlexDirection::Column,
                ..Default::default()
            })
            .over_content()
            .clipping(),
        );
        // The page's color behind its top half: the card it covers
        // doesn't show past its top corners, and the card's own end shows
        // past its bottom ones as it's pushed out.
        tree.add_child(
            sticky,
            Panel::new(Style {
                position: Position::Absolute,
                inset: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::auto(),
                },
                size: Size {
                    width: Dimension::auto(),
                    height: Dimension::length(HEAD / 2.0),
                },
                ..Default::default()
            })
            .background(theme::BG),
        );
        let sticky_head = tree.add_child(
            sticky,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::auto(),
                    height: Dimension::length(HEAD + CORNER),
                },
                ..Default::default()
            })
            .background(theme::PR_STRIP)
            .border(1.0, theme::BORDER)
            .rounded(CORNER),
        );
        let sticky_edge = tree.add_child(
            sticky,
            Panel::new(Style {
                position: Position::Absolute,
                inset: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::auto(),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                size: Size {
                    width: Dimension::auto(),
                    height: Dimension::length(1.0),
                },
                ..Default::default()
            })
            .background(theme::BORDER),
        );
        tree.set_hidden(sticky, true);
        self.ui = Some(FilesUi {
            area,
            top,
            tree: tree_id,
            scroll,
            doc,
            sticky,
            sticky_head,
            sticky_edge,
            sticky_end: (CORNER, 0.0),
            nodes,
            tree_key: None,
            order: Rc::default(),
            cards: Vec::new(),
            sticky_shows: None,
            sticky_shift: 0.0,
            seen_offset: None,
            current: None,
        });
    }

    /// How many files are marked viewed, of how many.
    pub fn viewed(&self) -> (usize, usize) {
        let f = self.files.as_deref().unwrap_or(&[]);
        (f.iter().filter(|f| f.viewed).count(), f.len())
    }

    /// The files the filter lets through.
    fn shown_files(&self) -> Vec<&ChangedFile> {
        let q = self.filter.trim().to_lowercase();
        self.files
            .iter()
            .flatten()
            .filter(|f| q.is_empty() || f.path.to_lowercase().contains(&q))
            .collect()
    }

    /// The files read: those marked viewed start folded, as GitHub's
    /// (the first time they're seen).
    pub fn set_files(&mut self, files: Vec<ChangedFile>) {
        let seen: HashSet<&str> = self
            .files
            .iter()
            .flatten()
            .map(|f| f.path.as_str())
            .collect();
        let fold: Vec<String> = files
            .iter()
            .filter(|f| f.viewed && !seen.contains(f.path.as_str()))
            .map(|f| f.path.clone())
            .collect();
        self.folded.extend(fold);
        // Their texts may have changed.
        self.texts.clear();
        self.files = Some(files);
    }

    /// A file's new version arrived (for showing more of it).
    pub fn set_text(&mut self, path: &str, text: &str) {
        self.reading.remove(path);
        self.texts.insert(
            path.to_string(),
            Rc::new(text.lines().map(expand_tabs).collect()),
        );
    }

    /// One of the tab's controls: what to ask the workbench, and whether
    /// the tab is to be built again.
    pub fn ask(
        &mut self,
        tree: &mut WidgetTree,
        a: FilesAsk,
        pr: &crate::github::Pr,
    ) -> (Vec<PrAsk>, bool) {
        let mut out = Vec::new();
        match a {
            FilesAsk::Fold(path) => {
                if !self.folded.remove(&path) {
                    self.folded.insert(path.clone());
                }
                self.keep_header_in_view(tree, &path);
            }
            FilesAsk::Viewed(path, on) => {
                if let Some(f) = self.files.iter_mut().flatten().find(|f| f.path == path) {
                    f.viewed = on;
                }
                // GitHub folds a file marked viewed, and opens it again.
                if on {
                    self.folded.insert(path.clone());
                } else {
                    self.folded.remove(&path);
                }
                self.keep_header_in_view(tree, &path);
                out.push(PrAsk::Viewed(pr.clone(), path, on));
            }
            FilesAsk::Jump(path) => {
                self.jump(tree, &path);
                return (out, false);
            }
            FilesAsk::Filter(q) => self.filter = q,
            FilesAsk::Comment(t) => {
                if t != self.commenting {
                    self.line_text.borrow_mut().clear();
                }
                self.commenting = t;
            }
            FilesAsk::Keep => {
                let body = self.line_text.borrow().trim().to_string();
                if let Some(t) = self.commenting.take()
                    && !body.is_empty()
                {
                    self.pending.push(new_comment(&t, body));
                }
                self.line_text.borrow_mut().clear();
            }
            FilesAsk::Drop(i) => {
                if i < self.pending.len() {
                    self.pending.remove(i);
                }
            }
            FilesAsk::Suggest => {
                self.suggest(tree);
                return (out, false);
            }
            FilesAsk::Expand(path, hunk) => {
                *self.expanded.entry((path.clone(), hunk)).or_default() += STEP;
                if !self.texts.contains_key(&path) && self.reading.insert(path.clone()) {
                    out.push(PrAsk::FileText(pr.clone(), path));
                }
            }
            FilesAsk::Submitted => self.pending.clear(),
        }
        (out, true)
    }

    /// The suggestion block for the lines commented on, at the caret.
    fn suggest(&mut self, tree: &mut WidgetTree) {
        let Some(t) = &self.commenting else { return };
        let lines: Vec<String> = self
            .shown
            .get(&t.path)
            .map(|s| {
                s.rows
                    .iter()
                    .filter_map(|r| match r {
                        Row::Line(l, _) if t.side == "RIGHT" => l
                            .new
                            .filter(|n| (t.start..=t.line).contains(n))
                            .map(|_| l.text.clone()),
                        Row::Line(l, _) => l
                            .old
                            .filter(|n| (t.start..=t.line).contains(n) && l.kind != Kind::Added)
                            .map(|_| l.text.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let Some(id) = self.line_field else { return };
        if let Some(tf) = tree.get_mut::<TextField>(id) {
            let sel = tf.selection();
            let lead = if tf.text()[..sel.start].ends_with('\n') || sel.start == 0 {
                ""
            } else {
                "\n"
            };
            let block = format!("{lead}```suggestion\n{}\n```\n", lines.join("\n"));
            let caret = sel.start + block.len();
            tf.replace(sel, &block, caret..caret);
            *self.line_text.borrow_mut() = tf.text().to_string();
            tree.set_focus(Some(id));
        }
    }

    /// Before a file folds or unfolds: when its header is above the top
    /// (the sticky one was used), scroll it to the top, as GitHub does.
    fn keep_header_in_view(&self, tree: &mut WidgetTree, path: &str) {
        let Some(ui) = &self.ui else { return };
        let Some(&(_, card)) = ui.cards.iter().find(|(p, _)| p == path) else {
            return;
        };
        let (view, f, doc) = (tree.frame(ui.scroll), tree.frame(card), tree.frame(ui.doc));
        if f.y < view.y
            && let Some(sv) = tree.get_mut::<ScrollView>(ui.scroll)
        {
            sv.set_offset_y(f.y - doc.y);
            tree.invalidate(view);
        }
    }

    /// Scroll a file's card to the top.
    fn jump(&self, tree: &mut WidgetTree, path: &str) {
        let Some(ui) = &self.ui else { return };
        let Some(&(_, card)) = ui.cards.iter().find(|(p, _)| p == path) else {
            return;
        };
        let (f, doc) = (tree.frame(card), tree.frame(ui.doc));
        ScrollView::scroll_to_y(tree, ui.scroll, f.y - doc.y);
    }

    /// Each frame: the sticky header shows the file whose card runs
    /// under the top (and the tree selects it), only when the scroll
    /// moved.
    pub(super) fn frame_with(&mut self, b: &mut Builder) {
        let tree = &mut *b.tree;
        let Some(ui) = &mut self.ui else { return };
        if tree.is_hidden(ui.area) {
            return;
        }
        let offset = tree
            .get_mut_quiet::<ScrollView>(ui.scroll)
            .map_or(0.0, |s| s.offset().1);
        if ui.seen_offset == Some(offset) {
            return;
        }
        // Cards just added aren't laid out yet (all at 0, so all would
        // be "above the top", the last current): wait for their layout.
        if ui
            .cards
            .first()
            .is_some_and(|(_, c)| tree.frame(*c).h <= 0.0)
        {
            return;
        }
        ui.seen_offset = Some(offset);
        let view = tree.frame(ui.scroll);
        // The last card starting at or above the top.
        let k = ui
            .cards
            .partition_point(|(_, c)| tree.frame(*c).y <= view.y + 1.0);
        let under = k.checked_sub(1).map(|k| &ui.cards[k]);
        let current = under.or(ui.cards.first()).map(|(p, _)| p.clone());
        if current != ui.current {
            ui.current = current.clone();
            if let Some(p) = &current
                && let Some(node) = ui.nodes.borrow().iter().position(|n| n.as_ref() == Some(p))
                && let Some(v) = tree.get_mut::<TreeView>(ui.tree)
            {
                v.select_node(node as u32);
                let f = tree.frame(ui.tree);
                tree.invalidate(f);
            }
        }
        // As CSS's `position: sticky`: held at the top while its card
        // runs under it, then pushed up and out by the card's end, so it
        // never covers the next card.
        let mut shift = 0.0;
        let mut left = CORNER;
        let sticky = under.and_then(|(p, c)| {
            let f = tree.frame(*c);
            shift = (f.y + f.h - (view.y + HEAD)).min(0.0);
            // What's left of the card under the header's bottom.
            left = (f.y + f.h - (view.y + HEAD)).max(0.0);
            (f.y < view.y && f.y + f.h > view.y).then(|| p.clone())
        });
        let file = sticky
            .as_ref()
            .and_then(|p| self.files.iter().flatten().find(|f| f.path == *p).cloned());
        let Some(ui) = &mut self.ui else { return };
        let shift = if file.is_some() { shift.round() } else { 0.0 };
        // Masked by its card: square at the bottom while the card goes on
        // under it, then ending with the card, its corners the card's.
        let run = left.round().min(CORNER);
        let dy = CORNER - 0.5 - run;
        let inset = if dy > 0.0 {
            CORNER - (CORNER * CORNER - dy * dy).max(0.0).sqrt()
        } else {
            0.0
        };
        if (run, inset) != ui.sticky_end {
            ui.sticky_end = (run, inset);
            if let Some(p) = tree.get_mut::<Panel>(ui.sticky_head) {
                p.style.size.height = Dimension::length(HEAD + run);
            }
            if let Some(p) = tree.get_mut::<Panel>(ui.sticky_edge) {
                p.style.inset.left = LengthPercentageAuto::length(inset);
                p.style.inset.right = LengthPercentageAuto::length(inset);
            }
            let f = tree.frame(ui.sticky);
            tree.invalidate(f);
        }
        if shift != ui.sticky_shift {
            let before = b.tree.frame(ui.sticky);
            ui.sticky_shift = shift;
            if let Some(p) = b.tree.get_mut::<Panel>(ui.sticky) {
                p.style.inset.top = LengthPercentageAuto::length(shift);
            }
            b.tree.invalidate(before);
        }
        let shows = file.as_ref().map(|f| (f.path.clone(), f.viewed));
        if shows == ui.sticky_shows {
            return;
        }
        ui.sticky_shows = shows;
        let (sticky, head) = (ui.sticky, ui.sticky_head);
        for c in b.tree.children(head).to_vec() {
            b.tree.remove(c);
        }
        b.tree.set_hidden(sticky, file.is_none());
        if let Some(f) = file {
            b.file_header(head, &f, false, true);
        }
        let r = b.tree.frame(sticky);
        b.tree.invalidate(r);
        b.tree.set_needs_layout();
    }
}

/// The tree's root: the files' paths are under it.
fn pr_root() -> std::path::PathBuf {
    std::path::PathBuf::from("/")
}

fn new_comment(t: &LineTarget, body: String) -> NewComment {
    NewComment {
        path: t.path.clone(),
        line: t.line as usize,
        side: t.side.clone(),
        body,
        start_line: (t.start < t.line).then_some(t.start as usize),
    }
}

fn expand_tabs(s: &str) -> String {
    if s.contains('\t') {
        s.replace('\t', "    ")
    } else {
        s.to_string()
    }
}

/// A file's rows: each hunk under its `@@` row (gone once everything
/// above it shows), lines shown around them, the words changed within
/// lines paired off in a change, and the end's row while there may be
/// more below.
pub fn rows(
    hunks: &[Hunk],
    expanded: &dyn Fn(usize) -> u32,
    text: Option<&[String]>,
    deleted: bool,
) -> Vec<Row> {
    let mut out = Vec::new();
    let mut prev_end = 0u32;
    let context = |out: &mut Vec<Row>, from: u32, to: u32, shift: i64| {
        let Some(text) = text else { return };
        for n in from..to {
            let Some(t) = text.get(n as usize - 1) else {
                break;
            };
            out.push(Row::Line(
                Line {
                    kind: Kind::Context,
                    old: u32::try_from(n as i64 + shift).ok(),
                    new: Some(n),
                    text: t.clone(),
                    no_newline: false,
                },
                Vec::new(),
            ));
        }
    };
    for (k, h) in hunks.iter().enumerate() {
        let gap = h.new_start.saturating_sub(prev_end + 1);
        let shown = if text.is_some() {
            expanded(k).min(gap)
        } else {
            0
        };
        let hidden = gap - shown;
        if hidden > 0 || k == 0 {
            out.push(Row::Gap {
                hunk: k,
                header: h.header.clone(),
                hidden: Some(hidden),
            });
        }
        let shift = h.old_start as i64 - h.new_start as i64;
        context(&mut out, h.new_start - shown, h.new_start, shift);
        let start = out.len();
        for l in &h.lines {
            let mut l = l.clone();
            l.text = expand_tabs(&l.text);
            out.push(Row::Line(l, Vec::new()));
        }
        pair_words(&mut out[start..]);
        prev_end = h.new_end().max(prev_end);
    }
    // Below the last hunk.
    if let Some(last) = hunks.last() {
        let k = hunks.len();
        let shift = last.old_start as i64 - last.new_start as i64
            + last
                .lines
                .iter()
                .filter(|l| l.kind == Kind::Removed)
                .count() as i64
            - last.lines.iter().filter(|l| l.kind == Kind::Added).count() as i64;
        match text {
            Some(t) => {
                let after = (t.len() as u32).saturating_sub(prev_end);
                let shown = expanded(k).min(after);
                context(&mut out, prev_end + 1, prev_end + 1 + shown, shift);
                if after > shown {
                    out.push(Row::Gap {
                        hunk: k,
                        header: String::new(),
                        hidden: Some(after - shown),
                    });
                }
            }
            None if !deleted => out.push(Row::Gap {
                hunk: k,
                header: String::new(),
                hidden: None,
            }),
            None => {}
        }
    }
    out
}

/// In each run of removed lines followed by added ones, the n-th removed
/// paired with the n-th added: the words that differ.
fn pair_words(rows: &mut [Row]) {
    let kind = |r: &Row| match r {
        Row::Line(l, _) => Some(l.kind),
        _ => None,
    };
    let mut i = 0;
    while i < rows.len() {
        if kind(&rows[i]) != Some(Kind::Removed) {
            i += 1;
            continue;
        }
        let del = i;
        while i < rows.len() && kind(&rows[i]) == Some(Kind::Removed) {
            i += 1;
        }
        let add = i;
        while i < rows.len() && kind(&rows[i]) == Some(Kind::Added) {
            i += 1;
        }
        let pairs = (add - del).min(i - add);
        for p in 0..pairs {
            let (Row::Line(o, _), Row::Line(n, _)) = (&rows[del + p], &rows[add + p]) else {
                continue;
            };
            let (wo, wn) = oxide_git::word_changes(&o.text, &n.text);
            // A line changed all over reads better without.
            let all = |w: &[Range<usize>], len: usize| {
                w.iter().map(|r| r.len()).sum::<usize>() * 10 >= len * 7
            };
            if all(&wo, o.text.len()) && all(&wn, n.text.len()) {
                continue;
            }
            if let Row::Line(_, w) = &mut rows[del + p] {
                *w = wo;
            }
            if let Row::Line(_, w) = &mut rows[add + p] {
                *w = wn;
            }
        }
    }
}

/// The colours of a file's rows: the old version's lines (context and
/// removed) and the new's (context and added) each coloured as a whole.
fn row_styles(rows: &[Row], lang: &str, styler: &CodeStyler) -> Vec<Spans> {
    let mut old = String::new();
    let mut new = String::new();
    let mut at: Vec<Option<(bool, usize)>> = Vec::with_capacity(rows.len());
    let (mut no, mut nn) = (0, 0);
    for r in rows {
        match r {
            Row::Line(l, _) => {
                let into_new = l.kind != Kind::Removed;
                let (buf, n) = if into_new {
                    (&mut new, &mut nn)
                } else {
                    (&mut old, &mut no)
                };
                buf.push_str(&l.text);
                buf.push('\n');
                at.push(Some((into_new, *n)));
                *n += 1;
            }
            // A break between hunks: a blank line keeps them apart.
            Row::Gap { .. } => {
                at.push(None);
                for (buf, n) in [(&mut old, &mut no), (&mut new, &mut nn)] {
                    buf.push('\n');
                    *n += 1;
                }
            }
        }
    }
    let (so, sn) = if lang.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        (styler(lang, &old), styler(lang, &new))
    };
    at.into_iter()
        .map(|a| match a {
            Some((true, i)) => sn.get(i).cloned().unwrap_or_default(),
            Some((false, i)) => so.get(i).cloned().unwrap_or_default(),
            None => Vec::new(),
        })
        .collect()
}

/// The language to colour a file as: its extension, or its name.
fn lang_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() => ext.to_lowercase(),
        _ => name.to_string(),
    }
}

impl Builder<'_> {
    /// The Files changed tab: the tree (when the files changed), each
    /// file's card.
    pub(super) fn files_tab(&mut self, page: &mut Page) {
        let d = &page.data;
        let n = d.pr.number;
        let Some(ui) = &page.files.ui else { return };
        let (top, doc, tree_id) = (ui.top, ui.doc, ui.tree);
        for c in self.tree.children(top).to_vec() {
            self.tree.remove(c);
        }
        for c in self.tree.children(doc).to_vec() {
            self.tree.remove(c);
        }
        self.header(top, d);
        let row = self.tabs(top, d, Tab::Files);
        self.files_tools(row, page);
        let fs = &page.files;
        let Some(_) = &fs.files else {
            let at = self.panel(doc, padded(row_style(8.0), 0.0, 24.0));
            self.add(at, Spinner::new());
            self.add(at, muted("Reading the changes\u{2026}"));
            return;
        };
        // The tree, when the files (or the filter) changed.
        let shown: Vec<ChangedFile> = fs.shown_files().into_iter().cloned().collect();
        let key: Vec<String> = shown
            .iter()
            .map(|f| format!("{}{}", f.letter(), f.path))
            .collect();
        if page.files.ui.as_ref().and_then(|u| u.tree_key.as_ref()) != Some(&key) {
            let root = pr_root();
            let list: Vec<FileStatus> = shown
                .iter()
                .map(|f| FileStatus {
                    path: root.join(&f.path),
                    kind: match f.letter() {
                        'A' => StatusKind::Added,
                        'D' => StatusKind::Deleted,
                        _ => StatusKind::Modified,
                    },
                })
                .collect();
            let icons = self.env.icons.clone();
            let built = crate::log::changes_tree(&root, &list, &|name: &str| icons(name));
            let nodes: Vec<Option<String>> = (0..built.tree.nodes.len() as u32)
                .map(|id| {
                    let node = &built.tree.nodes[id as usize];
                    (!node.is_dir).then(|| built.tree.path(id))
                })
                .collect();
            let order = tree_order(&built.tree.nodes, &nodes);
            if let Some(ui) = &mut page.files.ui {
                *ui.nodes.borrow_mut() = nodes;
                ui.order = Rc::new(order);
                ui.tree_key = Some(key);
                ui.current = None;
            }
            if let Some(v) = self.tree.get_mut::<TreeView>(tree_id) {
                v.set_tree(built.tree);
                v.set_node_icons(built.icons);
                v.set_node_spans(built.spans);
                v.expand_all();
            }
            let f = self.tree.frame(tree_id);
            self.tree.invalidate(f);
        }
        let mut shown = shown;
        if let Some(ui) = &page.files.ui {
            let order = ui.order.clone();
            shown.sort_by_key(|f| order.get(&f.path).copied().unwrap_or(usize::MAX));
        }
        let mut cards = Vec::new();
        if shown.is_empty() {
            self.add(doc, muted("No changed files match the filter."));
        }
        for f in &shown {
            let card = self.file_card(doc, f, page, n);
            cards.push((f.path.clone(), card));
        }
        if let Some(ui) = &mut page.files.ui {
            ui.cards = cards;
            ui.seen_offset = None;
            ui.sticky_shows = None;
        }
    }

    /// At the tabs' right, for the files: how many you've viewed, and
    /// Review Changes (Finish Your Review, with comments kept).
    fn files_tools(&mut self, row: WidgetId, page: &Page) {
        let (viewed, all) = page.files.viewed();
        if page.files.files.is_some() {
            self.add(row, muted(format!("   {viewed} / {all} viewed")));
        }
        let pr = &page.data.pr;
        if pr.state != "open" {
            return;
        }
        let kept = page.files.pending.len();
        let title = if kept == 0 {
            "Review Changes".to_string()
        } else {
            format!("Finish Your Review ({kept})")
        };
        let ask = PrAsk::SubmitReview(pr.clone(), page.files.pending.clone());
        let gap = self.panel(row, {
            let mut s = row_style(0.0);
            s.size.width = Dimension::length(12.0);
            s
        });
        let _ = gap;
        self.add(
            row,
            Button::new(title)
                .size(ButtonSize::Compact)
                .default_button()
                .on_click(self.asker(ask)),
        );
    }

    /// A file's header: fold, its icon and path (copied by the button
    /// beside it), +/− with the blocks, Viewed, and its menu.
    fn file_header(
        &mut self,
        parent: WidgetId,
        f: &ChangedFile,
        folded: bool,
        sticky: bool,
    ) -> WidgetId {
        let n = self.number;
        let path = f.path.clone();
        let head = self.panel(parent, {
            let mut s = padded(row_style(8.0), 12.0, 0.0);
            s.size.height = Dimension::length(if sticky { HEAD - 2.0 } else { HEAD });
            s.flex_shrink = 0.0;
            s
        });
        let fold = self.asker(PrAsk::Page(n, PageAsk::Files(FilesAsk::Fold(path.clone()))));
        self.add(
            head,
            Glyph::new(
                if folded {
                    oxide_ui::icons::chevron_right()
                } else {
                    oxide_ui::icons::chevron_down()
                }
                .clone(),
                16.0,
            )
            .named(if folded {
                "Show the file"
            } else {
                "Hide the file"
            })
            .on_click(fold),
        );
        self.add(head, Glyph::new((self.env.icons)(&path), 16.0));
        let shown = match &f.previous {
            Some(p) if *p != f.path => format!("{p} \u{2192} {}", f.path),
            _ => f.path.clone(),
        };
        let mut label = Label::new(shown.clone()).text_style(mono()).elide();
        label.set_tooltip(Some(shown));
        self.add(head, label);
        let copy = path.clone();
        self.add(
            head,
            Glyph::new(oxide_ui::icons::general_copy().clone(), 14.0)
                .named("Copy the file's path")
                .on_click(move |_| oxide_ui::clipboard::set(&copy)),
        );
        self.add(head, spacer());
        if f.additions + f.deletions > 0 {
            self.add(
                head,
                Label::new(format!("+{}", f.additions)).color(theme::AGENT_ADDED),
            );
            self.add(
                head,
                Label::new(format!("\u{2212}{}", f.deletions)).color(theme::AGENT_REMOVED),
            );
            self.add(head, Blocks::new(f.additions, f.deletions));
        }
        let (s, p) = (self.shared.clone(), path.clone());
        self.add(
            head,
            Toggle::new("Viewed", f.viewed).on_change(move |_, on| {
                s.borrow_mut().asks.push(PrAsk::Page(
                    n,
                    PageAsk::Files(FilesAsk::Viewed(p.clone(), on)),
                ));
            }),
        );
        let pr = self.pr.clone();
        let menu = self.menu(vec![
            ("Open in Editor".into(), PrAsk::OpenFile(path.clone())),
            (
                "Show Diff Side by Side".into(),
                PrAsk::FileDiff(pr.clone(), path.clone()),
            ),
            ("Copy Path".into(), PrAsk::Copy(path.clone())),
            (
                "View File on GitHub".into(),
                PrAsk::OpenUrl(format!(
                    "{}/blob/{}/{}",
                    repo_url(&pr.url),
                    if pr.head_sha.is_empty() {
                        &pr.head_ref
                    } else {
                        &pr.head_sha
                    },
                    path
                )),
            ),
        ]);
        self.add(
            head,
            Glyph::new(oxide_ui::icons::more_vertical().clone(), 16.0)
                .named("More")
                .on_click(menu),
        );
        head
    }

    /// A file's card: its header, then (unless folded) its diff with the
    /// threads, kept comments and the comment box under their lines.
    fn file_card(
        &mut self,
        parent: WidgetId,
        f: &ChangedFile,
        page: &mut Page,
        n: u64,
    ) -> WidgetId {
        let card = self.card(parent, theme::BORDER);
        if let Some(p) = self.tree.get_mut::<Panel>(card) {
            p.style.flex_shrink = 0.0;
        }
        let fs = &page.files;
        let folded = fs.folded.contains(&f.path);
        let head_bg = self.tree.add_child(
            card,
            Panel::new(column_style(0.0)).background(theme::PR_STRIP),
        );
        self.file_header(head_bg, f, folded, false);
        if folded {
            return card;
        }
        self.add(card, Hairline(theme::BORDER.into()));
        let Some(patch) = &f.patch else {
            let why = if f.status == "renamed" && f.additions + f.deletions == 0 {
                "File renamed without changes."
            } else if f.additions + f.deletions == 0 {
                "Binary file not shown."
            } else {
                "Large diffs are not rendered here."
            };
            let row = self.panel(card, padded(row_style(8.0), 16.0, 12.0));
            self.add(row, muted(why));
            if f.additions + f.deletions > 0 {
                self.add(
                    row,
                    Link::new("Show Diff Side by Side")
                        .on_click(self.asker(PrAsk::FileDiff(self.pr.clone(), f.path.clone()))),
                );
            }
            return card;
        };
        // The rows, and their colours if they're as last time.
        let hunks = parse_patch(patch);
        let path = f.path.clone();
        let text = fs.texts.get(&path).cloned();
        let expanded = |k: usize| fs.expanded.get(&(path.clone(), k)).copied().unwrap_or(0);
        let rows = rows(
            &hunks,
            &expanded,
            text.as_deref().map(Vec::as_slice),
            f.status == "removed",
        );
        let (rows, styles) = match page.files.shown.get(&path) {
            Some(s) if *s.rows == rows => (s.rows.clone(), s.styles.clone()),
            _ => {
                let s = Shown {
                    rows: Rc::new(rows),
                    styles: Rc::default(),
                };
                let out = (s.rows.clone(), s.styles.clone());
                page.files.shown.insert(path.clone(), s);
                out
            }
        };
        let fs = &page.files;
        let digits = rows
            .iter()
            .filter_map(|r| match r {
                Row::Line(l, _) => l.old.max(l.new),
                _ => None,
            })
            .max()
            .unwrap_or(1)
            .to_string()
            .len()
            .max(2);
        // What goes under a row: threads on its line, comments kept, the
        // comment box.
        let on_row = |r: &Row, side: &str, line: u32| match r {
            Row::Line(l, _) => match side {
                "LEFT" => l.kind != Kind::Added && l.old == Some(line),
                _ => l.kind != Kind::Removed && l.new == Some(line),
            },
            _ => false,
        };
        let threads: Vec<&PageThread> = page
            .data
            .threads
            .iter()
            .filter(|t| t.path == path && t.line.is_some())
            .collect();
        let mut under: Vec<Vec<Under>> = vec![Vec::new(); rows.len()];
        for t in &threads {
            let side = if t.side.is_empty() {
                "RIGHT"
            } else {
                t.side.as_str()
            };
            let line = t.line.unwrap_or(0) as u32;
            if let Some(i) = rows.iter().position(|r| on_row(r, side, line)) {
                under[i].push(Under::Thread(t.id.clone()));
            }
        }
        for (k, c) in fs
            .pending
            .iter()
            .enumerate()
            .filter(|(_, c)| c.path == path)
        {
            if let Some(i) = rows.iter().position(|r| on_row(r, &c.side, c.line as u32)) {
                under[i].push(Under::Kept(k));
            }
        }
        let mut selected = None;
        if let Some(t) = fs.commenting.as_ref().filter(|t| t.path == path)
            && let Some(i) = rows.iter().position(|r| on_row(r, &t.side, t.line))
        {
            under[i].push(Under::Box);
            let first = rows
                .iter()
                .position(|r| on_row(r, &t.side, t.start))
                .unwrap_or(i);
            selected = Some(first..i + 1);
        }
        let can_comment = page.data.pr.state == "open" && !page.data.viewer.login.is_empty();
        let body = self.panel(card, column_style(0.0));
        let mut from = 0;
        for (i, here) in under.iter().enumerate() {
            if here.is_empty() && i + 1 < rows.len() {
                continue;
            }
            let view = PatchView {
                rows: rows.clone(),
                range: from..i + 1,
                styles: styles.clone(),
                styler: self.env.styler.clone(),
                lang: lang_of(&path),
                digits,
                can_comment,
                hover: None,
                press: None,
                drag: None,
                selected: selected.clone(),
                scroll_x: 0.0,
                shaped: HashMap::new(),
                shaped_scale: 0.0,
                digit_w: 0.0,
                on_comment: {
                    let (s, rows, path) = (self.shared.clone(), rows.clone(), path.clone());
                    Some(Box::new(move |_: &mut EventCx, a: usize, b: usize| {
                        if let Some(t) = target(&rows, &path, a, b) {
                            s.borrow_mut()
                                .asks
                                .push(PrAsk::Page(n, PageAsk::Files(FilesAsk::Comment(Some(t)))));
                        }
                    }))
                },
                on_expand: {
                    let (s, path) = (self.shared.clone(), path.clone());
                    Some(Box::new(move |_: &mut EventCx, hunk: usize| {
                        s.borrow_mut().asks.push(PrAsk::Page(
                            n,
                            PageAsk::Files(FilesAsk::Expand(path.clone(), hunk)),
                        ));
                    }))
                },
            };
            self.add(body, view);
            from = i + 1;
            for u in here {
                let slot = self.panel(body, {
                    let mut s = padded(column_style(0.0), 12.0, 8.0);
                    s.border = oxide_ui::kit::taffy::Rect {
                        left: LengthPercentage::length(0.0),
                        right: LengthPercentage::length(0.0),
                        top: LengthPercentage::length(0.0),
                        bottom: LengthPercentage::length(0.0),
                    };
                    s
                });
                match u {
                    Under::Thread(id) => {
                        if let Some(t) = page.data.threads.iter().find(|t| t.id == *id) {
                            self.thread_in_diff(slot, t, page);
                        }
                    }
                    Under::Kept(k) => self.kept(slot, *k, page),
                    Under::Box => self.line_box(slot, page),
                }
            }
        }
        card
    }

    /// A comment kept for the review, under its line.
    fn kept(&mut self, parent: WidgetId, k: usize, page: &Page) {
        let n = self.number;
        let Some(c) = page.files.pending.get(k) else {
            return;
        };
        let card = self.card(parent, theme::BORDER);
        let head = self.card_header(card, true);
        self.avatar(head, &page.data.viewer, 20.0);
        self.add(head, bold(page.data.viewer.login.clone()));
        self.add(head, badge("Pending"));
        self.add(head, spacer());
        self.add(
            head,
            Link::new("Delete")
                .on_click(self.asker(PrAsk::Page(n, PageAsk::Files(FilesAsk::Drop(k))))),
        );
        let body = self.panel(card, padded(column_style(8.0), 16.0, 12.0));
        self.markdown(body, &c.body);
    }

    /// The comment box under the lines commented on: the toolbar (with
    /// Suggest), the field, Cancel, Add Single Comment and Start a Review
    /// (Add Review Comment once one is kept).
    fn line_box(&mut self, parent: WidgetId, page: &Page) {
        let n = self.number;
        let fs = &page.files;
        let Some(t) = fs.commenting.clone() else {
            return;
        };
        let card = self.card(parent, theme::BORDER);
        let head = self.card_header(card, false);
        let what = if t.start < t.line {
            format!(
                "Comment on lines {}{} to {}{}",
                side_mark(&t.side),
                t.start,
                side_mark(&t.side),
                t.line
            )
        } else {
            format!("Comment on line {}{}", side_mark(&t.side), t.line)
        };
        self.add(head, muted(what));
        self.add(head, spacer());
        self.add(
            head,
            Glyph::new(oxide_ui::icons::vcs_diff().clone(), 16.0)
                .named("Insert a suggestion")
                .on_click(self.asker(PrAsk::Page(n, PageAsk::Files(FilesAsk::Suggest)))),
        );
        self.md_toolbar(head, n, Field::Line);
        let body = self.panel(card, padded(column_style(8.0), 12.0, 10.0));
        let text = fs.line_text.clone();
        let t2 = text.clone();
        let mut field = TextField::new("Leave a comment")
            .max_lines(16)
            .min_lines(3)
            .on_change(move |_, s| *t2.borrow_mut() = s.to_string());
        field.set_text(text.borrow().clone());
        self.line_field = Some(self.add(body, field));
        let buttons = self.panel(body, {
            let mut s = row_style(8.0);
            s.justify_content = JustifyContent::FLEX_END;
            s
        });
        self.add(
            buttons,
            Button::new("Cancel")
                .outlined()
                .on_click(self.asker(PrAsk::Page(n, PageAsk::Files(FilesAsk::Comment(None))))),
        );
        let reviewing = !fs.pending.is_empty();
        let (s, pr, tx, tg) = (
            self.shared.clone(),
            self.pr.clone(),
            text.clone(),
            t.clone(),
        );
        let single = Button::new("Add Single Comment").on_click(move |_| {
            let body = tx.borrow().trim().to_string();
            if body.is_empty() {
                return;
            }
            tx.borrow_mut().clear();
            let mut sh = s.borrow_mut();
            sh.asks
                .push(PrAsk::Page(n, PageAsk::Files(FilesAsk::Comment(None))));
            sh.asks
                .push(PrAsk::LineComment(pr.clone(), new_comment(&tg, body)));
        });
        let keep = Button::new(if reviewing {
            "Add Review Comment"
        } else {
            "Start a Review"
        })
        .on_click({
            let (s, tx) = (self.shared.clone(), text);
            move |_| {
                if tx.borrow().trim().is_empty() {
                    return;
                }
                s.borrow_mut()
                    .asks
                    .push(PrAsk::Page(n, PageAsk::Files(FilesAsk::Keep)));
            }
        });
        // The review's is the default, as GitHub's.
        self.add(buttons, single.outlined());
        self.add(buttons, keep.default_button());
    }

    /// A thread under its line: its comments and foot, without the file
    /// and lines the conversation shows above it.
    fn thread_in_diff(&mut self, parent: WidgetId, t: &PageThread, page: &Page) {
        self.thread_with(parent, t, page, true);
    }
}

/// What goes under a diff's row.
#[derive(Clone, Debug)]
enum Under {
    Thread(String),
    Kept(usize),
    Box,
}

fn side_mark(side: &str) -> &'static str {
    if side == "LEFT" { "L" } else { "R" }
}

/// The lines between rows `a` and `b` (either order) as a comment's
/// target: on the side of the last; the first on the same side.
fn target(rows: &[Row], path: &str, a: usize, b: usize) -> Option<LineTarget> {
    let (lo, hi) = (a.min(b), a.max(b));
    let Row::Line(last, _) = rows.get(hi)? else {
        return None;
    };
    let (side, line) = last.target();
    let start = rows[lo..=hi]
        .iter()
        .find_map(|r| match r {
            Row::Line(l, _) if l.target().0 == side => Some(l.target().1),
            _ => None,
        })
        .unwrap_or(line);
    Some(LineTarget {
        path: path.to_string(),
        side: side.to_string(),
        start: start.min(line),
        line,
    })
}

/// "https://github.com/o/r/pull/7" → "https://github.com/o/r".
fn repo_url(pr_url: &str) -> String {
    match pr_url.rfind("/pull/") {
        Some(i) => pr_url[..i].to_string(),
        None => pr_url.to_string(),
    }
}

/// GitHub's five blocks: green for the share added, red for removed.
pub struct Blocks {
    add: u64,
    del: u64,
}

impl Blocks {
    fn new(add: u64, del: u64) -> Self {
        Self { add, del }
    }

    /// Each block's colour.
    fn colours(&self) -> [Option<Token>; 5] {
        let total = self.add + self.del;
        let mut out = [None; 5];
        if total == 0 {
            return out;
        }
        let filled = total.min(5) as usize;
        let green = ((self.add as f32 / total as f32) * filled as f32).round() as usize;
        for (i, c) in out.iter_mut().enumerate().take(filled) {
            *c = Some(if i < green {
                theme::AGENT_ADDED
            } else {
                theme::AGENT_REMOVED
            });
        }
        out
    }
}

impl Widget for Blocks {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::length(5.0 * 8.0 + 4.0 * 2.0),
                height: Dimension::length(8.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        for (i, c) in self.colours().into_iter().enumerate() {
            let r = Rect::new(b.x + i as f32 * 10.0, b.y, 8.0, 8.0);
            let color = c.map_or(theme::FILL.get(), |t| t.get());
            cx.scene.quad(Quad::fill(r, color).rounded(2.0));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node
            .set_label(format!("{} additions, {} deletions", self.add, self.del));
    }

    oxide_ui::impl_as_any!();
}

type CommentCallback = Box<dyn FnMut(&mut EventCx, usize, usize)>;
type ExpandCallback = Box<dyn FnMut(&mut EventCx, usize)>;

/// Some of a file's diff rows (up to the next thread or comment box):
/// both line numbers, the marker and the code, coloured; hovering a line
/// shows its `+`, which (or a drag down the `+`s) comments on it; a click
/// on an `@@` row shows more.
pub struct PatchView {
    rows: Rc<Vec<Row>>,
    range: Range<usize>,
    styles: Rc<RefCell<Option<Rc<Vec<Spans>>>>>,
    styler: CodeStyler,
    lang: String,
    digits: usize,
    can_comment: bool,
    hover: Option<usize>,
    press: Option<usize>,
    drag: Option<usize>,
    /// The rows a comment's being written on.
    selected: Option<Range<usize>>,
    /// Sideways, for lines wider than the card.
    scroll_x: f32,
    shaped: HashMap<usize, ShapedLine>,
    shaped_scale: f32,
    digit_w: f32,
    on_comment: Option<CommentCallback>,
    on_expand: Option<ExpandCallback>,
}

impl PatchView {
    fn number_w(&self) -> f32 {
        self.digits as f32 * self.digit_w.max(6.0) + 20.0
    }

    fn gutter(&self) -> f32 {
        2.0 * self.number_w()
    }

    /// The row (absolute) under a point.
    fn row_at(&self, b: Rect, y: f32) -> Option<usize> {
        if y < b.y {
            return None;
        }
        let i = self.range.start + ((y - b.y) / ROW) as usize;
        (i < self.range.end).then_some(i)
    }

    fn row_rect(&self, b: Rect, i: usize) -> Rect {
        Rect::new(b.x, b.y + (i - self.range.start) as f32 * ROW, b.w, ROW)
    }

    /// Where a hovered line's `+` is.
    fn plus_rect(&self, b: Rect, i: usize) -> Rect {
        let r = self.row_rect(b, i);
        Rect::new(b.x + self.gutter() - 4.0, r.y + 1.0, 18.0, ROW - 2.0)
    }

    fn is_line(&self, i: usize) -> bool {
        matches!(self.rows.get(i), Some(Row::Line(..)))
    }

    fn repaint_rows(&self, cx: &mut EventCx, rows: &[Option<usize>]) {
        let b = cx.bounds();
        for i in rows.iter().flatten() {
            if self.range.contains(i) {
                cx.set_needs_display_in(self.row_rect(b, *i));
            }
        }
    }

    /// The rows a drag down the `+`s covers.
    fn dragged(&self) -> Option<Range<usize>> {
        let (a, b) = (self.press?, self.drag.or(self.press)?);
        Some(a.min(b)..a.max(b) + 1)
    }

    /// The widest line (logical px), from the characters' count.
    fn widest(&self) -> f32 {
        let chars = self.rows[self.range.clone()]
            .iter()
            .map(|r| match r {
                Row::Line(l, _) => l.text.chars().count(),
                Row::Gap { header, .. } => header.chars().count(),
            })
            .max()
            .unwrap_or(0);
        chars as f32 * self.digit_w.max(6.0) + 40.0
    }
}

impl Widget for PatchView {
    fn theme_changed(&mut self) {
        self.shaped.clear();
        *self.styles.borrow_mut() = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(self.range.len() as f32 * ROW),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.shaped_scale != s {
            self.shaped.clear();
            self.shaped_scale = s;
            let zero = cx
                .text
                .shape_line("0", &[], theme::TEXT_MUTED.get(), &mono(), s);
            self.digit_w = zero.width / s;
        }
        if !cx.scene.shows(b) {
            return;
        }
        if self.styles.borrow().is_none() {
            let st = row_styles(&self.rows, &self.lang, &self.styler);
            *self.styles.borrow_mut() = Some(Rc::new(st));
        }
        let styles = self.styles.borrow().clone().unwrap_or_default();
        let (nw, gutter) = (self.number_w(), self.gutter());
        let style = mono();
        let dragged = self.dragged();
        let mut plus = None;
        for i in self.range.clone() {
            let r = self.row_rect(b, i);
            if !cx.scene.shows(r) {
                continue;
            }
            let text_y = |h: f32| r.y + (ROW - h / s) / 2.0;
            match &self.rows[i] {
                Row::Gap { header, hidden, .. } => {
                    cx.scene
                        .quad(Quad::fill(r, Paint::Faded(theme::ACCENT, 0.08).get()));
                    let g = Rect::new(r.x, r.y, gutter, ROW);
                    cx.scene
                        .quad(Quad::fill(g, Paint::Faded(theme::ACCENT, 0.16).get()));
                    if *hidden != Some(0) {
                        if self.hover == Some(i) {
                            cx.scene
                                .quad(Quad::fill(g, Paint::Faded(theme::ACCENT, 0.3).get()));
                        }
                        let icon = if header.is_empty() {
                            oxide_ui::icons::arrow_down()
                        } else if hidden.is_some_and(|h| h <= STEP) {
                            oxide_ui::icons::general_expand_all()
                        } else {
                            oxide_ui::icons::arrow_up()
                        };
                        cx.text.paint_icon(
                            cx.scene,
                            icon,
                            (r.x + gutter / 2.0 - 8.0, r.y + (ROW - 16.0) / 2.0),
                            16.0,
                            1.0,
                        );
                    }
                    if !header.is_empty() {
                        let l = self.shaped.entry(i).or_insert_with(|| {
                            cx.text
                                .shape_line(header, &[], theme::TEXT_MUTED.get(), &style, s)
                        });
                        let code = Rect::new(r.x + gutter, r.y, (r.w - gutter).max(0.0), ROW);
                        cx.scene.push_clip(code);
                        cx.text.paint_line(
                            cx.scene,
                            l,
                            (r.x + gutter + 10.0 - self.scroll_x, text_y(l.height)),
                        );
                        cx.scene.pop_clip();
                    }
                }
                Row::Line(line, words) => {
                    let (bg, edge, word, mark) = match line.kind {
                        Kind::Added => (
                            Some(Paint::Faded(theme::DIFF_ADDED, 0.65)),
                            Some(Paint::Faded(theme::DIFF_STRIPE_ADDED, 0.3)),
                            Paint::Faded(theme::DIFF_ADDED_WORD, 0.85),
                            "+",
                        ),
                        Kind::Removed => (
                            Some(Paint::Faded(theme::DIFF_DELETED, 0.65)),
                            Some(Paint::Faded(theme::DIFF_STRIPE_DELETED, 0.3)),
                            Paint::Faded(theme::DIFF_REMOVED_WORD, 0.85),
                            "\u{2212}",
                        ),
                        Kind::Context => (None, None, Paint::Faded(theme::ACCENT, 0.0), " "),
                    };
                    if let Some(bg) = bg {
                        cx.scene.quad(Quad::fill(r, bg.get()));
                    }
                    if let Some(e) = edge {
                        cx.scene
                            .quad(Quad::fill(Rect::new(r.x, r.y, gutter, ROW), e.get()));
                    }
                    let picked = self.selected.as_ref().is_some_and(|x| x.contains(&i))
                        || dragged.as_ref().is_some_and(|x| x.contains(&i));
                    if picked {
                        cx.scene
                            .quad(Quad::fill(r, Paint::Faded(theme::ACCENT, 0.18).get()));
                    }
                    // The numbers, right-aligned in their columns.
                    for (k, num) in [line.old, line.new].into_iter().enumerate() {
                        let Some(num) = num else { continue };
                        let l = cx.text.shape_line(
                            &num.to_string(),
                            &[],
                            theme::TEXT_MUTED.get(),
                            &style,
                            s,
                        );
                        let x = r.x + nw * (k as f32 + 1.0) - 10.0 - l.width / s;
                        cx.text.paint_line(cx.scene, &l, (x, text_y(l.height)));
                    }
                    let code = Rect::new(r.x + gutter, r.y, (r.w - gutter).max(0.0), ROW);
                    cx.scene.push_clip(code);
                    let x0 = r.x + gutter + 22.0 - self.scroll_x;
                    let mk = cx
                        .text
                        .shape_line(mark, &[], theme::TEXT_MUTED.get(), &style, s);
                    cx.text.paint_line(
                        cx.scene,
                        &mk,
                        (r.x + gutter + 8.0 - self.scroll_x, text_y(mk.height)),
                    );
                    let spans = styles.get(i).cloned().unwrap_or_default();
                    let l = self.shaped.entry(i).or_insert_with(|| {
                        cx.text.shape_line_styled(
                            &line.text,
                            &spans,
                            theme::UI_TEXT.get(),
                            &style,
                            s,
                        )
                    });
                    for w in words {
                        let (a, z) = (l.x_for_byte(w.start) / s, l.x_for_byte(w.end) / s);
                        if z > a {
                            cx.scene.quad(
                                Quad::fill(
                                    Rect::new(x0 + a, r.y + 1.0, z - a, ROW - 2.0),
                                    word.get(),
                                )
                                .rounded(2.0),
                            );
                        }
                    }
                    cx.text.paint_line(cx.scene, l, (x0, text_y(l.height)));
                    cx.scene.pop_clip();
                    if self.can_comment
                        && (self.hover == Some(i) && self.press.is_none() || self.press == Some(i))
                    {
                        plus = Some(self.plus_rect(b, i));
                    }
                }
            }
        }
        // The hovered line's `+`, on a layer of its own: over the line's
        // marker and code (a layer draws its quads before its glyphs).
        if let Some(p) = plus {
            cx.scene.push_layer();
            cx.scene
                .quad(Quad::fill(p, theme::ACCENT.get()).rounded(4.0));
            let c = theme::TEXT_ON_ACCENT.get();
            let (cx0, cy0) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
            cx.scene
                .quad(Quad::fill(Rect::new(cx0 - 4.5, cy0 - 0.75, 9.0, 1.5), c));
            cx.scene
                .quad(Quad::fill(Rect::new(cx0 - 0.75, cy0 - 4.5, 1.5, 9.0), c));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseEntered | Event::MouseMoved { .. } => {
                let pos = match event {
                    Event::MouseMoved { pos } => *pos,
                    _ => return false,
                };
                let row = self.row_at(b, pos.1);
                if row != self.hover {
                    let before = self.hover;
                    self.hover = row;
                    self.repaint_rows(cx, &[before, row]);
                }
                false
            }
            Event::MouseExited => {
                let before = self.hover.take();
                self.repaint_rows(cx, &[before]);
                false
            }
            Event::MouseDown { pos, .. } => {
                let Some(i) = self.row_at(b, pos.1) else {
                    return false;
                };
                match &self.rows[i] {
                    Row::Gap { hunk, hidden, .. } if *hidden != Some(0) => {
                        let hunk = *hunk;
                        if let Some(f) = &mut self.on_expand {
                            f(cx, hunk);
                        }
                        true
                    }
                    Row::Line(..) if self.can_comment => {
                        let p = self.plus_rect(b, i);
                        let hit = pos.0 >= p.x - 2.0 && pos.0 <= p.x + p.w + 2.0;
                        if hit {
                            self.press = Some(i);
                            self.drag = Some(i);
                            self.repaint_rows(cx, &[Some(i)]);
                        }
                        hit
                    }
                    _ => false,
                }
            }
            Event::MouseDragged { pos } if self.press.is_some() => {
                let row = self
                    .row_at(b, pos.1.clamp(b.y, b.y + b.h - 1.0))
                    .filter(|&r| self.is_line(r));
                if row.is_some() && row != self.drag {
                    let old = self.dragged();
                    self.drag = row;
                    cx.set_needs_display_in(b);
                    let _ = old;
                }
                true
            }
            Event::MouseUp { .. } if self.press.is_some() => {
                let (a, z) = (
                    self.press.take().unwrap_or(0),
                    self.drag.take().unwrap_or(0),
                );
                cx.set_needs_display_in(b);
                if let Some(f) = &mut self.on_comment {
                    f(cx, a, z);
                }
                true
            }
            Event::Scroll {
                dx,
                dy,
                precise: true,
            } if dx.abs() > dy.abs() => {
                let max = (self.widest() - (b.w - self.gutter())).max(0.0);
                let s = cx.scale().max(1.0);
                let x = ((self.scroll_x + dx).clamp(0.0, max) * s).round() / s;
                if x == self.scroll_x {
                    return max > 0.0;
                }
                self.scroll_x = x;
                cx.set_needs_display_in(b);
                true
            }
            _ => false,
        }
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        match self.hover.and_then(|i| self.rows.get(i)) {
            Some(Row::Gap {
                hidden: Some(h),
                header,
                ..
            }) if *h > 0 => Some(if *h <= STEP {
                format!("Show {h} hidden line{}", if *h == 1 { "" } else { "s" })
            } else if header.is_empty() {
                "Show more below".to_string()
            } else {
                "Show more above".to_string()
            }),
            Some(Row::Gap { hidden: None, .. }) => Some("Show more below".to_string()),
            _ => None,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Table);
        cx.node.set_label("Changes");
        let b = cx.bounds;
        for i in self.range.clone().take(400) {
            let mut node = accesskit::Node::new(accesskit::Role::Row);
            let text = match &self.rows[i] {
                Row::Gap { header, hidden, .. } => match hidden {
                    Some(0) | None if header.is_empty() => "More below".to_string(),
                    _ => header.clone(),
                },
                Row::Line(l, _) => {
                    let what = match l.kind {
                        Kind::Added => "Added",
                        Kind::Removed => "Removed",
                        Kind::Context => "Unchanged",
                    };
                    let num = l.new.or(l.old).unwrap_or(0);
                    format!("{what} line {num}: {}", l.text)
                }
            };
            node.set_label(text);
            node.set_bounds(cx.rect(self.row_rect(b, i)));
            cx.add_virtual_child(i as u32, node);
        }
    }

    oxide_ui::impl_as_any!();
}

/// Each file's place in the tree as it shows (depth first, children in
/// their order): the cards are laid out in the same order (D-1150).
fn tree_order(
    tree: &[oxide_ui::tree::Node],
    files: &[Option<String>],
) -> std::collections::HashMap<String, usize> {
    let mut out = std::collections::HashMap::new();
    let mut stack = vec![0u32];
    while let Some(id) = stack.pop() {
        if let Some(Some(path)) = files.get(id as usize) {
            let at = out.len();
            out.insert(path.clone(), at);
        }
        if let Some(node) = tree.get(id as usize) {
            stack.extend(node.children.iter().rev());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files arriving after the tab first showed (as they do from
    /// GitHub): it stays at the top, the first file selected.
    #[test]
    fn files_arriving_late_start_at_the_top_with_the_first_selected() {
        let shared = Rc::new(RefCell::new(super::super::Shared::default()));
        let mut tree = WidgetTree::new();
        let mut p = super::super::tests::page(&mut tree, &shared);
        let env = super::super::tests::test_env();
        p.ask(&mut tree, PageAsk::Tab(Tab::Files), &shared, &env);
        lay_out_at(&mut tree, 500.0);
        p.frame(&mut tree, &shared, &env);
        p.set_files(&mut tree, fixture_files(), &shared, &env);
        // A frame before the layout, as the app may run one.
        p.frame(&mut tree, &shared, &env);
        for _ in 0..3 {
            lay_out_at(&mut tree, 500.0);
            for a in std::mem::take(&mut shared.borrow_mut().asks) {
                if let PrAsk::Page(_, ask) = a {
                    p.ask(&mut tree, ask, &shared, &env);
                }
            }
            p.frame(&mut tree, &shared, &env);
        }
        let ui = p.files.ui.as_ref().unwrap();
        let offset = tree
            .get_mut_quiet::<ScrollView>(ui.scroll)
            .unwrap()
            .offset()
            .1;
        assert_eq!(offset, 0.0, "at the top");
        assert_eq!(ui.current.as_deref(), Some("docs/logo.png"));
        let sel = tree
            .get_mut_quiet::<TreeView>(ui.tree)
            .unwrap()
            .selected_node();
        assert_eq!(
            ui.nodes.borrow()[sel as usize].as_deref(),
            Some("docs/logo.png")
        );
    }

    #[test]
    fn cards_follow_the_trees_order() {
        let root = std::path::PathBuf::from("/pr");
        let list: Vec<FileStatus> = ["z.rs", "a/y.rs", "a/b/x.rs", "B.md"]
            .iter()
            .map(|p| FileStatus {
                path: root.join(p),
                kind: StatusKind::Modified,
            })
            .collect();
        let built = crate::log::changes_tree(&root, &list, &|_| oxide_ui::icons::folder().clone());
        let nodes: Vec<Option<String>> = (0..built.tree.nodes.len() as u32)
            .map(|id| (!built.tree.nodes[id as usize].is_dir).then(|| built.tree.path(id)))
            .collect();
        let order = tree_order(&built.tree.nodes, &nodes);
        let mut paths: Vec<&str> = vec!["z.rs", "a/y.rs", "a/b/x.rs", "B.md"];
        paths.sort_by_key(|p| order[*p]);
        // Folders first (a, then a/b inside it), then files by name.
        assert_eq!(paths, ["a/b/x.rs", "a/y.rs", "B.md", "z.rs"]);
    }

    fn hunks() -> Vec<Hunk> {
        parse_patch(
            "@@ -3,3 +3,3 @@ fn a()\n c\n-let x = 1;\n+let x = 2;\n e\n@@ -40,2 +40,3 @@\n p\n+q\n r",
        )
    }

    #[test]
    fn rows_show_hunks_and_more_once_the_text_is_read() {
        let h = hunks();
        let none = |_: usize| 0;
        let r = rows(&h, &none, None, false);
        // @@, 4 lines, @@, 3 lines, and the end's row (more may be below).
        assert_eq!(r.len(), 1 + 4 + 1 + 3 + 1);
        assert!(matches!(
            &r[0],
            Row::Gap {
                hunk: 0,
                hidden: Some(2),
                ..
            }
        ));
        assert!(matches!(
            &r[5],
            Row::Gap {
                hunk: 1,
                hidden: Some(34),
                ..
            }
        ));
        assert!(matches!(
            &r[9],
            Row::Gap {
                hunk: 2,
                hidden: None,
                ..
            }
        ));
        // The words that changed, paired.
        let Row::Line(_, w) = &r[2] else { panic!() };
        assert_eq!(w.len(), 1);
        // With the text: 20 more above the second hunk, and below.
        let text: Vec<String> = (1..=50).map(|n| format!("line {n}")).collect();
        let some = |k: usize| if k == 1 || k == 2 { 20 } else { 0 };
        let r = rows(&h, &some, Some(&text), false);
        let Row::Gap { hidden, .. } = &r[5] else {
            panic!()
        };
        assert_eq!(*hidden, Some(14));
        let Row::Line(l, _) = &r[6] else { panic!() };
        assert_eq!((l.new, l.old), (Some(20), Some(20)));
        // Below the last hunk (it ends at 42 new, 41 old): 8 lines.
        let tail: Vec<&Row> = r
            .iter()
            .rev()
            .take_while(
                |r| matches!(r, Row::Line(l, _) if l.kind == Kind::Context && l.new > Some(42)),
            )
            .collect();
        assert_eq!(tail.len(), 8);
        let Row::Line(l, _) = tail[tail.len() - 1] else {
            panic!()
        };
        assert_eq!((l.new, l.old), (Some(43), Some(42)));
        assert!(!matches!(r.last(), Some(Row::Gap { .. })));
    }

    #[test]
    fn a_drag_comments_on_lines_on_one_side() {
        let h = hunks();
        let r = rows(&h, &|_| 0, None, false);
        // From the removed line to the context line after the added one:
        // the new version's lines, from the added one.
        let t = target(&r, "a.rs", 4, 2).unwrap();
        assert_eq!((t.side.as_str(), t.start, t.line), ("RIGHT", 4, 5));
        let t = target(&r, "a.rs", 2, 2).unwrap();
        assert_eq!((t.side.as_str(), t.start, t.line), ("LEFT", 4, 4));
        assert!(target(&r, "a.rs", 0, 0).is_none(), "not on an @@ row");
        let c = new_comment(&target(&r, "a.rs", 1, 4).unwrap(), "Hm".into());
        assert_eq!((c.start_line, c.line), (Some(3), 5));
    }

    fn fixture_files() -> Vec<ChangedFile> {
        crate::pr_files::parse_files(
            &serde_json::from_str(include_str!("../../github_pr_files_fixture.json")).unwrap(),
        )
    }

    fn lay_out(tree: &mut WidgetTree) {
        lay_out_at(tree, 900.0);
    }

    fn lay_out_at(tree: &mut WidgetTree, h: f32) {
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1400.0, h), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
    }

    /// Files changed (D-1150): its files asked for once; each file's
    /// card, the thread under its line; Viewed folds a file; a line's
    /// comment box takes the focus, and a comment kept shows under its
    /// line with Finish Your Review counting it.
    #[test]
    fn files_changed_shows_cards_threads_and_comment_boxes() {
        let mut tree = WidgetTree::new();
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let mut p = super::super::tests::page(&mut tree, &shared);
        let env = super::super::tests::test_env();
        shared.borrow_mut().asks.clear();
        p.ask(&mut tree, PageAsk::Tab(Tab::Files), &shared, &env);
        let asks = std::mem::take(&mut shared.borrow_mut().asks);
        assert!(
            matches!(asks.as_slice(), [PrAsk::Files(pr)] if pr.number == 7),
            "{asks:?}"
        );
        p.set_files(&mut tree, fixture_files(), &shared, &env);
        lay_out(&mut tree);
        let ui = p.files.ui.as_ref().unwrap();
        assert!(!tree.is_hidden(ui.area) && tree.is_hidden(p.scroll));
        assert_eq!(ui.cards.len(), 5);
        // README.md came viewed, so folded: a header only.
        assert_eq!(p.files.viewed(), (1, 5));
        let readme = ui.cards.iter().find(|(f, _)| f == "README.md").unwrap().1;
        assert_eq!(tree.children(readme).len(), 1);
        // The thread on src/hello.rs's line 12 is under it: two diff
        // pieces around it.
        let hello = ui
            .cards
            .iter()
            .find(|(f, _)| f == "src/hello.rs")
            .unwrap()
            .1;
        let body = *tree.children(hello).last().unwrap();
        let kids = tree.children(body).to_vec();
        let views = kids
            .iter()
            .filter(|k| tree.get_mut_quiet::<PatchView>(**k).is_some())
            .count();
        assert_eq!((kids.len(), views), (3, 2));
        // Viewed folds it, and asks GitHub.
        p.ask(
            &mut tree,
            PageAsk::Files(FilesAsk::Viewed("src/hello.rs".into(), true)),
            &shared,
            &env,
        );
        let asks = std::mem::take(&mut shared.borrow_mut().asks);
        assert!(matches!(&asks[..], [PrAsk::Viewed(_, f, true)] if f == "src/hello.rs"));
        let ui = p.files.ui.as_ref().unwrap();
        let hello = ui
            .cards
            .iter()
            .find(|(f, _)| f == "src/hello.rs")
            .unwrap()
            .1;
        assert_eq!(tree.children(hello).len(), 1);
        // A comment on src/french.rs's lines 2 to 3, kept for the review.
        let t = LineTarget {
            path: "src/french.rs".into(),
            side: "RIGHT".into(),
            start: 2,
            line: 3,
        };
        p.ask(
            &mut tree,
            PageAsk::Files(FilesAsk::Comment(Some(t))),
            &shared,
            &env,
        );
        let f = p.files.line_field.expect("the comment box");
        lay_out(&mut tree);
        p.frame(&mut tree, &shared, &env);
        assert_eq!(tree.focused(), Some(f));
        tree.get_mut::<TextField>(f)
            .unwrap()
            .set_text("Why a space?");
        *p.files.line_text.borrow_mut() = "Why a space?".into();
        p.ask(&mut tree, PageAsk::Files(FilesAsk::Suggest), &shared, &env);
        assert!(
            p.files
                .line_text
                .borrow()
                .contains("```suggestion\n\nuse crate::Greeter;\n```")
        );
        p.ask(&mut tree, PageAsk::Files(FilesAsk::Keep), &shared, &env);
        assert!(p.files.line_field.is_none());
        assert_eq!(p.files.pending.len(), 1);
        assert_eq!(p.files.pending[0].start_line, Some(2));
        assert_eq!(p.files.pending[0].line, 3);
        lay_out(&mut tree);
        // Submitted: the kept comments are gone.
        p.ask(
            &mut tree,
            PageAsk::Files(FilesAsk::Submitted),
            &shared,
            &env,
        );
        assert!(p.files.pending.is_empty());
        // Filtered: only the Rust files.
        p.ask(
            &mut tree,
            PageAsk::Files(FilesAsk::Filter(".rs".into())),
            &shared,
            &env,
        );
        assert_eq!(p.files.ui.as_ref().unwrap().cards.len(), 3);
        lay_out(&mut tree);
    }

    /// The sticky header (D-1150), as CSS's `position: sticky`: shown once
    /// its card's own header is above the top, pushed up by the card's
    /// end, gone with the card.
    #[test]
    fn the_sticky_header_stays_within_its_card() {
        let mut tree = WidgetTree::new();
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let mut p = super::super::tests::page(&mut tree, &shared);
        let env = super::super::tests::test_env();
        p.ask(&mut tree, PageAsk::Tab(Tab::Files), &shared, &env);
        p.set_files(&mut tree, fixture_files(), &shared, &env);
        // Short, so the first card's end can scroll to the top.
        lay_out_at(&mut tree, 400.0);
        let (scroll, sticky, card, doc) = {
            let ui = p.files.ui.as_ref().unwrap();
            (
                ui.scroll,
                ui.sticky,
                ui.cards
                    .iter()
                    .find(|(f, _)| f == "src/hello.rs")
                    .unwrap()
                    .1,
                ui.doc,
            )
        };
        let at = |tree: &mut WidgetTree, p: &mut Page, y: f32| {
            ScrollView::scroll_to_y(tree, scroll, y);
            p.frame(tree, &shared, &env);
            lay_out_at(tree, 400.0);
        };
        let top = tree.frame(scroll).y;
        let (start, end) = {
            let (c, d) = (tree.frame(card), tree.frame(doc));
            (c.y - d.y, c.y + c.h - d.y)
        };
        at(&mut tree, &mut p, start - 1.0);
        assert!(tree.is_hidden(sticky), "its own header shows");
        at(&mut tree, &mut p, start + 60.0);
        assert!(!tree.is_hidden(sticky));
        assert_eq!(tree.frame(sticky).y, top);
        // 10 px of the card left under the top: pushed up, its foot on
        // the card's.
        at(&mut tree, &mut p, end - 10.0);
        assert!(!tree.is_hidden(sticky));
        let f = tree.frame(sticky);
        assert_eq!(f.y + f.h, top + 10.0);
        at(&mut tree, &mut p, end + 5.0);
        assert!(tree.is_hidden(sticky), "gone with its card");
    }

    #[test]
    fn blocks_share_out_the_change() {
        assert_eq!(
            Blocks::new(8, 2).colours(),
            [
                Some(theme::AGENT_ADDED),
                Some(theme::AGENT_ADDED),
                Some(theme::AGENT_ADDED),
                Some(theme::AGENT_ADDED),
                Some(theme::AGENT_REMOVED)
            ]
        );
        assert_eq!(Blocks::new(1, 1).colours()[2], None);
        assert_eq!(Blocks::new(0, 0).colours(), [None; 5]);
        assert_eq!(lang_of("src/a.RS"), "rs");
        assert_eq!(lang_of("Makefile"), "Makefile");
        assert_eq!(
            repo_url("https://github.com/o/r/pull/7"),
            "https://github.com/o/r"
        );
    }
}
