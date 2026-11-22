//! The diff viewer (D-153), IntelliJ's side by side: the old version on the
//! left (read-only), the new one on the right (the live document, editable,
//! when it's the working copy), a divider joining each change on both
//! sides. Changed lines are tinted (green added, blue modified, grey
//! deleted) and the words that changed within modified lines brighter.
//! Scrolling either side scrolls the other so changes stay level; the
//! diff updates as you type.

use std::ops::Range;

use oxide_editor::EditorView;
use oxide_git::{LineChange, LineChangeKind};
use oxide_render::{Color, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel};
use oxide_ui::kit::{AccessCx, DrawCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

const ADDED: Color = Color::hex(0x294436);
const MODIFIED: Color = Color::hex(0x2b3a50);
const DELETED: Color = Color::hex(0x4b3434);
/// The words that changed within a modified line, brighter.
const MODIFIED_WORD: Color = Color::hex(0x3a5378);
const DIVIDER: f32 = 30.0;

fn tint(kind: LineChangeKind) -> Color {
    match kind {
        LineChangeKind::Added => ADDED,
        LineChangeKind::Modified => MODIFIED,
        LineChangeKind::Deleted => DELETED,
    }
}

/// Between the panes: each change joined from its lines on the left to its
/// lines on the right.
struct Divider {
    changes: Vec<LineChange>,
    /// Each pane's scroll and the y of its first line (window px).
    left: (f32, f32),
    right: (f32, f32),
    /// The panes' line height.
    line: f32,
}

impl Widget for Divider {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(DIVIDER),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(b, theme::BG));
        let line_h = self.line;
        let y = |(scroll, top): (f32, f32), line: usize| top + line as f32 * line_h - scroll;
        for c in &self.changes {
            let (l0, l1) = (y(self.left, c.old.start), y(self.left, c.old.end));
            let (r0, r1) = (y(self.right, c.new.start), y(self.right, c.new.end));
            if l1.max(r1) < b.y || l0.min(r0) > b.y + b.h {
                continue;
            }
            // A band from the left's lines to the right's, eased across,
            // in one-pixel columns (quads are all the renderer draws).
            let color = tint(c.kind);
            let steps = DIVIDER as usize;
            for i in 0..steps {
                let t = (i as f32 + 0.5) / steps as f32;
                let e = t * t * (3.0 - 2.0 * t);
                let top = l0 + (r0 - l0) * e;
                let bottom = (l1 + (r1 - l1) * e).max(top + 1.0);
                cx.scene.quad(Quad::fill(
                    Rect::new(b.x + i as f32, top, 1.0, bottom - top),
                    color,
                ));
            }
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Splitter);
    }

    oxide_ui::impl_as_any!();
}

/// An open diff: its widgets, and the texts' state.
pub struct DiffTab {
    pub container: WidgetId,
    left: WidgetId,
    right: WidgetId,
    divider: WidgetId,
    old: String,
    /// The right side's version when last diffed, and the scrolls synced.
    version: Option<u64>,
    scrolls: (f32, f32),
    /// The divider's view of the panes as last set: scrolls and tops.
    shown: Option<(f32, f32, f32, f32)>,
    changes: Vec<LineChange>,
}

/// Where line `line` of one side sits on the other: through the changes
/// above it, proportionally inside one. `old_to_new` maps left to right.
fn map_line(changes: &[LineChange], line: f32, old_to_new: bool) -> f32 {
    let mut shift = 0.0;
    for c in changes {
        let (from, to) = if old_to_new {
            (&c.old, &c.new)
        } else {
            (&c.new, &c.old)
        };
        if line < from.start as f32 {
            break;
        }
        if line < from.end as f32 {
            let t = (line - from.start as f32) / from.len().max(1) as f32;
            return to.start as f32 + t * to.len() as f32;
        }
        shift = to.end as f32 - from.end as f32;
    }
    line + shift
}

impl DiffTab {
    /// A diff of `old` (titled `old_title`) against `new`, a view the tab
    /// takes over (a shared view of the document, or a read-only one).
    pub fn new(
        tree: &mut WidgetTree,
        old: String,
        old_title: &str,
        mut new: EditorView,
        new_title: &str,
        highlight: oxide_editor::Highlighter,
    ) -> Self {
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
        let header = tree.add_child(
            container,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad,
                    right: pad,
                    top: LengthPercentage::length(6.0),
                    bottom: LengthPercentage::length(6.0),
                },
                ..Default::default()
            }),
        );
        let half = || Style {
            flex_grow: 1.0,
            flex_basis: Dimension::length(0.0),
            ..Default::default()
        };
        tree.add_child(
            header,
            Label::new(old_title)
                .color(theme::UI_TEXT_SECONDARY)
                .with_style(half()),
        );
        tree.add_child(
            header,
            Label::new(new_title)
                .color(theme::UI_TEXT_SECONDARY)
                .with_style(half()),
        );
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
        let mut left_view = EditorView::new(&old, None, highlight);
        left_view.buffer.set_read_only(true);
        left_view.set_minimap(false);
        new.set_minimap(false);
        let left = tree.add_child(body, left_view);
        let divider = tree.add_child(
            body,
            Divider {
                changes: Vec::new(),
                left: (0.0, 0.0),
                right: (0.0, 0.0),
                line: oxide_editor::LINE_HEIGHT,
            },
        );
        let right = tree.add_child(body, new);
        Self {
            container,
            left,
            right,
            divider,
            old,
            version: None,
            scrolls: (f32::NAN, f32::NAN),
            shown: None,
            changes: Vec::new(),
        }
    }

    pub fn left(&self) -> WidgetId {
        self.left
    }

    /// Both panes (for the editor settings, D-160).
    pub fn panes(&self) -> [WidgetId; 2] {
        [self.left, self.right]
    }

    /// Each frame: re-diff after the right side changes, keep the sides
    /// level as either scrolls, and repaint the divider when they move.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let Some(r) = tree.get_mut_quiet::<EditorView>(self.right) else {
            return;
        };
        let mut rects = r.sync_shared();
        rects.extend(r.restyle());
        let version = r.buffer.version();
        let changed = self.version != Some(version);
        if changed {
            self.version = Some(version);
            let new = r.buffer.text();
            self.changes = oxide_git::line_changes(&self.old, &new);
            let (old_bg, new_bg) = backgrounds(&self.old, &new, &self.changes);
            if r.set_backgrounds(new_bg.0, new_bg.1) {
                rects.push(tree.frame(self.right));
            }
            if let Some(l) = tree.get_mut_quiet::<EditorView>(self.left)
                && l.set_backgrounds(old_bg.0, old_bg.1)
            {
                rects.push(tree.frame(self.left));
            }
        }
        for rect in rects {
            tree.invalidate(rect);
        }
        let line = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(oxide_editor::LINE_HEIGHT, |e| e.line_height());
        // Scrolling: whichever side moved leads.
        let ls = tree
            .get_mut_quiet::<EditorView>(self.left)
            .map_or(0.0, |e| e.scroll_y);
        let rs = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(0.0, |e| e.scroll_y);
        let (pl, pr) = self.scrolls;
        let mut moved = changed || pl.is_nan();
        if rs != pr || pl.is_nan() {
            let to = map_line(&self.changes, rs / line, false) * line;
            moved |= self.scroll(tree, self.left, to);
        } else if ls != pl {
            let to = map_line(&self.changes, ls / line, true) * line;
            moved |= self.scroll(tree, self.right, to);
        }
        let ls = tree
            .get_mut_quiet::<EditorView>(self.left)
            .map_or(0.0, |e| e.scroll_y);
        let rs = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(0.0, |e| e.scroll_y);
        self.scrolls = (ls, rs);
        // The divider follows the panes' scrolls and where they sit (they
        // move when laid out).
        let (lt, rt) = (tree.frame(self.left).y, tree.frame(self.right).y);
        let shown = Some((ls, rs, lt, rt));
        if moved || shown != self.shown {
            self.shown = shown;
            let changes = self.changes.clone();
            if let Some(d) = tree.get_mut::<Divider>(self.divider) {
                d.changes = changes;
                d.left = (ls, lt);
                d.right = (rs, rt);
                d.line = line;
            }
        }
    }

    /// Scroll `editor` to `y` (whole device pixels, within its range);
    /// returns whether it moved. A programmatic scroll repaints the pane.
    fn scroll(&self, tree: &mut WidgetTree, editor: WidgetId, y: f32) -> bool {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let before = e.scroll_y;
        e.set_scroll_y(y);
        if e.scroll_y != before {
            let f = tree.frame(editor);
            tree.invalidate(f);
            return true;
        }
        false
    }
}

/// Styles worked out once, for a text that doesn't change (the old side).
pub struct Precomputed(pub Vec<Vec<(Range<usize>, oxide_render::SpanStyle)>>);

impl oxide_editor::LineStyles for Precomputed {
    fn line_styles(
        &self,
        _rope: &ropey::Rope,
        rows: Range<usize>,
    ) -> Vec<Vec<(Range<usize>, oxide_render::SpanStyle)>> {
        rows.map(|r| self.0.get(r).cloned().unwrap_or_default())
            .collect()
    }
}

type Backgrounds = (Vec<(Range<usize>, Color)>, Vec<(Range<usize>, Color)>);

/// Line and word backgrounds for both sides: (old, new).
fn backgrounds(old: &str, new: &str, changes: &[LineChange]) -> (Backgrounds, Backgrounds) {
    let line_starts = |s: &str| -> Vec<usize> {
        let mut v = vec![0];
        let mut chars = 0;
        for c in s.chars() {
            chars += 1;
            if c == '\n' {
                v.push(chars);
            }
        }
        v
    };
    let (os, ns) = (line_starts(old), line_starts(new));
    let olines: Vec<&str> = old.split_inclusive('\n').collect();
    let nlines: Vec<&str> = new.split_inclusive('\n').collect();
    let (mut o, mut n): (Backgrounds, Backgrounds) = Default::default();
    for c in changes {
        let color = tint(c.kind);
        o.0.push((c.old.clone(), color));
        n.0.push((c.new.clone(), color));
        if c.kind == LineChangeKind::Modified {
            let a = olines
                .get(c.old.clone())
                .map(|l| l.concat())
                .unwrap_or_default();
            let b = nlines
                .get(c.new.clone())
                .map(|l| l.concat())
                .unwrap_or_default();
            // Bytes in the hunk's text → chars in the document.
            let (wa, wb) = oxide_git::word_changes(&a, &b);
            let to_chars = |text: &str, base: usize, r: Range<usize>| {
                base + text[..r.start].chars().count()..base + text[..r.end].chars().count()
            };
            let (ob, nb) = (
                os[c.old.start.min(os.len() - 1)],
                ns[c.new.start.min(ns.len() - 1)],
            );
            o.1.extend(wa.into_iter().map(|r| (to_chars(&a, ob, r), MODIFIED_WORD)));
            n.1.extend(wb.into_iter().map(|r| (to_chars(&b, nb, r), MODIFIED_WORD)));
        }
    }
    (o, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_map_across_changes() {
        // Two lines inserted after line 2; line 5 removed.
        let changes = oxide_git::line_changes("0\n1\n2\n3\n4\n5\n6\n", "0\n1\n2\nA\nB\n3\n4\n6\n");
        assert_eq!(map_line(&changes, 1.0, true), 1.0, "above every change");
        assert_eq!(map_line(&changes, 3.0, true), 5.0, "below the insertion");
        assert_eq!(map_line(&changes, 5.0, false), 3.0, "and back");
        assert_eq!(map_line(&changes, 6.0, true), 7.0, "below both");
    }

    #[test]
    fn modified_lines_get_word_highlights() {
        let old = "a\nlet x = 1;\nz\n";
        let new = "a\nlet y = 1;\nz\n";
        let changes = oxide_git::line_changes(old, new);
        let ((ol, ow), (nl, nw)) = backgrounds(old, new, &changes);
        assert_eq!(ol, [(1..2, MODIFIED)]);
        assert_eq!(nl, [(1..2, MODIFIED)]);
        // `x` is char 6 of the old text, `y` of the new.
        assert_eq!(ow[0].0, 6..7);
        assert_eq!(nw[0].0, 6..7);
    }
}
