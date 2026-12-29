//! The Branches popup's widgets (D-318), as OpenIDEA's: a box (its
//! surface, and the keys the search field passes on), the search row
//! (the field, Fetch, Options), and the list of rows. `BranchesPopup`
//! opens it under the branch widget and, each frame, applies what was
//! asked: moving the selection, opening groups, a branch's submenu, and
//! what the workbench must do (`Outcome`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine, TextStyle};
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{
    ContextMenu, IconBar, MenuEntry, MenuRow, Panel, SearchField, scroll_view, ui_style,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use oxide_ui::theme;

use super::model::{self, Act, ActIcon, Memory, MenuItem, Op, Row, RowKind};

pub const WIDTH: f32 = 380.0;
const LIST_MAX: f32 = 440.0;
const SEP_H: f32 = 9.0;
/// Rows sit 6 px in from the popup's sides, their content 8 px further.
const INSET: f32 = 6.0;
const PAD: f32 = 8.0;
const RADIUS: f32 = 10.0;
const PAGE: usize = 10;

// OpenIDEA's dark tokens.
const BG: oxide_ui::theme::Token = oxide_ui::theme::MENU;
const BORDER: oxide_ui::theme::Token = oxide_ui::theme::MENU_BORDER;
const STRONG: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT;
const SECONDARY: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_DIM;
const MUTED: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
const SUBTLE: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_SUBTLE;
const FAINT: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_FAINT;
const ACCENT: oxide_ui::theme::Token = oxide_ui::theme::ACCENT;
const SELECTED: oxide_ui::theme::Token = oxide_ui::theme::LIST_SELECTION;
const HOVER: oxide_ui::theme::Token = oxide_ui::theme::HOVER;
const MATCH_BG: oxide_ui::theme::Token = oxide_ui::theme::MATCH_BACKGROUND;
const MATCH_FG: oxide_ui::theme::Token = oxide_ui::theme::MATCH_FOREGROUND;
/// IntelliJ's grey icons (#CED0D6) faded to OpenIDEA's subtle and faint
/// over the popup.
const ICON_SUBTLE: f32 = 0.44;
const ICON_FAINT: f32 = 0.32;

fn row_h() -> f32 {
    if theme::compact() { 22.0 } else { 24.0 }
}

fn height_of(r: &Row) -> f32 {
    if matches!(r.kind, RowKind::Separator) {
        SEP_H
    } else {
        row_h()
    }
}

/// What the popup's widgets ask (applied in `BranchesPopup::sync`).
#[derive(Clone, Debug, PartialEq)]
enum Req {
    Move(i32),
    Page(i32),
    Home,
    End,
    Enter,
    Right,
    Left,
    Close,
    /// ⌘C (S19): the selected branch's or tag's name.
    Copy,
    /// A row clicked (window px of its rect, for a submenu).
    Click(usize, Rect),
    Hover(usize),
    Favorite(String),
    Fetch,
    Options(Rect),
}

/// Shared by the popup's widgets and its owner.
#[derive(Default)]
struct Shared {
    rows: Vec<Row>,
    /// Each row's top (list px), and the list's height.
    tops: Vec<f32>,
    height: f32,
    active: Option<usize>,
    /// Bumped when the rows change (the list re-shapes).
    version: u64,
    query: String,
    query_changed: bool,
    reqs: Vec<Req>,
}

impl Shared {
    fn set_rows(&mut self, rows: Vec<Row>) {
        let mut y = 0.0;
        self.tops = rows
            .iter()
            .map(|r| {
                let t = y;
                y += height_of(r);
                t
            })
            .collect();
        self.height = y;
        self.rows = rows;
        self.version += 1;
    }

    fn row_at(&self, y: f32) -> Option<usize> {
        (0..self.rows.len())
            .find(|&i| y >= self.tops[i] && y < self.tops[i] + height_of(&self.rows[i]))
    }
}

/// The popup's box: OpenIDEA's surface, and the keys its search field
/// passes on.
struct BranchesBox {
    shared: Rc<RefCell<Shared>>,
    width: f32,
}

impl Widget for BranchesBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(self.width),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        // `--shadow-popup`: 0 6px 20px rgba(0,0,0,0.45).
        cx.scene.quad(
            Quad::fill(
                Rect::new(b.x, b.y + 6.0, b.w, b.h),
                oxide_ui::theme::SHADOW.get(),
            )
            .rounded(RADIUS)
            .blur(14.0),
        );
        cx.scene.quad(
            Quad::fill(b, BG.get())
                .rounded(RADIUS)
                .border(1.0, BORDER.get()),
        );
    }

    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        30.0
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let a = action;
        let req = if *a == actions::MOVE_UP {
            Req::Move(-1)
        } else if *a == actions::MOVE_DOWN {
            Req::Move(1)
        } else if *a == actions::PAGE_UP {
            Req::Page(-1)
        } else if *a == actions::PAGE_DOWN {
            Req::Page(1)
        } else if *a == actions::MOVE_TO_BEGINNING_OF_DOCUMENT {
            Req::Home
        } else if *a == actions::MOVE_TO_END_OF_DOCUMENT {
            Req::End
        } else if *a == actions::INSERT_NEWLINE {
            Req::Enter
        } else if *a == actions::MOVE_RIGHT {
            Req::Right
        } else if *a == actions::MOVE_LEFT {
            Req::Left
        } else if *a == actions::CANCEL {
            Req::Close
        } else if *a == actions::COPY {
            Req::Copy
        } else {
            return false;
        };
        self.shared.borrow_mut().reqs.push(req);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_UP,
            actions::MOVE_DOWN,
            actions::PAGE_UP,
            actions::PAGE_DOWN,
            actions::INSERT_NEWLINE,
            actions::CANCEL,
            actions::COPY,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Branches");
    }

    oxide_ui::impl_as_any!();
}

/// A row's shaped texts.
#[derive(Clone)]
struct Shaped {
    label: ShapedLine,
    keys: Option<ShapedLine>,
    upstream: Option<ShapedLine>,
    counts: Vec<ShapedLine>,
    badge: Option<ShapedLine>,
}

/// The list: every row drawn as OpenIDEA's, the active one filled; hover
/// selects; a click activates; a star toggles a favorite.
struct BranchList {
    shared: Rc<RefCell<Shared>>,
    shaped: Vec<Option<Shaped>>,
    shaped_for: (u64, f32),
    hover: Option<usize>,
    bounds: Rect,
}

pub(crate) fn icon_of(i: ActIcon) -> &'static Icon {
    match i {
        ActIcon::Warning => oxide_ui::icons::status_warning(),
        ActIcon::More => oxide_ui::icons::more_vertical(),
        ActIcon::Pull => oxide_ui::icons::vcs_update(),
        ActIcon::Commit => oxide_ui::icons::vcs_commit(),
        ActIcon::Push => oxide_ui::icons::vcs_push(),
        ActIcon::History => oxide_ui::icons::general_history(),
        ActIcon::Plus => oxide_ui::icons::general_add(),
        ActIcon::Branch => oxide_ui::icons::vcs_branch(),
        ActIcon::Star => oxide_ui::icons::vcs_favorite(),
        ActIcon::Diff => oxide_ui::icons::vcs_diff(),
        ActIcon::Trash => oxide_ui::icons::general_delete(),
    }
}

/// The indent of a row at `depth` in a row `w` wide (OpenIDEA's
/// `min(depth × 16px, 30 × depth / (depth + 3) %)`).
fn indent(depth: u16, w: f32) -> f32 {
    let d = f32::from(depth);
    (d * 16.0).min(30.0 * d / (d + 3.0) / 100.0 * w)
}

/// The star's box in a branch row (window px).
fn star_rect(row: Rect, depth: u16) -> Rect {
    let x = row.x + PAD + indent(depth, row.w - 2.0 * PAD);
    Rect::new(x, row.y + (row.h - 16.0) / 2.0, 16.0, 16.0)
}

impl BranchList {
    fn row_rect(&self, s: &Shared, i: usize) -> Rect {
        let b = self.bounds;
        Rect::new(
            b.x + INSET,
            b.y + s.tops[i],
            b.w - 2.0 * INSET,
            height_of(&s.rows[i]),
        )
    }

    fn shape(&mut self, cx: &mut DrawCx, s: &Shared) {
        let scale = cx.scale;
        if self.shaped_for == (s.version, scale) && self.shaped.len() == s.rows.len() {
            return;
        }
        self.shaped_for = (s.version, scale);
        self.shaped = vec![None; s.rows.len()];
        let _ = cx;
    }

    fn shaped_row(
        &mut self,
        text: &mut oxide_render::TextSystem,
        scale: f32,
        i: usize,
        r: &Row,
    ) -> Shaped {
        if let Some(Some(sh)) = self.shaped.get(i) {
            return sh.clone();
        }
        let ui = ui_style(13.0);
        let small = ui_style(12.0);
        let mono = TextStyle {
            family: theme::MONO_FONT.into(),
            size: 12.0,
            line_height: 1.2,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let base = match &r.kind {
            RowKind::Group { .. } => SECONDARY,
            _ => STRONG,
        };
        let spans: Vec<(std::ops::Range<usize>, Color)> = r
            .matched
            .iter()
            .map(|m| (m.clone(), MATCH_FG.get()))
            .collect();
        let label = text.shape_line(r.label(), &spans, base.get(), &ui, scale);
        let mut sh = Shaped {
            label,
            keys: None,
            upstream: None,
            counts: Vec::new(),
            badge: None,
        };
        match &r.kind {
            RowKind::Action { keys, .. } if !keys.is_empty() => {
                sh.keys = Some(text.shape_line(keys, &[], SUBTLE.get(), &small, scale));
            }
            RowKind::Branch {
                current,
                ahead,
                behind,
                upstream,
                ..
            } => {
                if *current {
                    sh.badge =
                        Some(text.shape_line("current", &[], ACCENT.get(), &ui_style(11.0), scale));
                }
                for n in [*behind, *ahead] {
                    if n > 0 {
                        sh.counts.push(text.shape_line(
                            &n.to_string(),
                            &[],
                            STRONG.get(),
                            &mono,
                            scale,
                        ));
                    }
                }
                if let Some(u) = upstream {
                    sh.upstream = Some(text.shape_line(u, &[], MUTED.get(), &ui, scale));
                }
            }
            _ => {}
        }
        if let Some(slot) = self.shaped.get_mut(i) {
            *slot = Some(sh.clone());
        }
        sh
    }
}

impl Widget for BranchList {
    fn style(&self) -> Style {
        let h = self.shared.borrow().height;
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(h),
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        self.bounds = cx.bounds();
        let shared = self.shared.clone();
        let s = shared.borrow();
        self.shape(cx, &s);
        let scale = cx.scale;
        let clip = cx.scene.current_clip();
        let snap = |v: f32| (v * scale).round() / scale;
        for i in 0..s.rows.len() {
            let r = self.row_rect(&s, i);
            if r.y + r.h < clip.y || r.y > clip.y + clip.h {
                continue;
            }
            let row = &s.rows[i];
            // In line with the rows' selection and hover (D-446).
            if matches!(row.kind, RowKind::Separator) {
                let y = snap(r.y + (r.h / 2.0).floor());
                cx.scene.quad(Quad::fill(
                    Rect::new(r.x, y, r.w, 1.0 / scale),
                    BORDER.get(),
                ));
                continue;
            }
            if s.active == Some(i) {
                cx.scene.quad(Quad::fill(r, SELECTED.get()).rounded(5.0));
            } else if self.hover == Some(i) {
                cx.scene.quad(Quad::fill(r, HOVER.get()).rounded(5.0));
            }
            let sh = self.shaped_row(cx.text, scale, i, row);
            let inner = r.w - 2.0 * PAD;
            let mut x = r.x + PAD + indent(row.depth(), inner);
            let right = r.x + r.w - PAD;
            let mid = |h: f32| snap(r.y + (r.h - h) / 2.0);
            let icon = |cx: &mut DrawCx, icon: &Icon, x: f32, size: f32, o: f32| {
                cx.text.paint_icon(cx.scene, icon, (x, mid(size)), size, o);
            };
            let mut label_end = right;
            match &row.kind {
                RowKind::Action { icon: i, .. } => {
                    icon(cx, icon_of(*i), x, 14.0, ICON_SUBTLE);
                    x += 14.0 + 8.0;
                    if let Some(k) = &sh.keys {
                        let kx = right - k.width / scale;
                        cx.text.paint_line(cx.scene, k, (kx, mid(k.height / scale)));
                        label_end = kx - 8.0;
                    }
                }
                RowKind::Group { expanded, .. } | RowKind::Folder { expanded, .. } => {
                    let chev = if *expanded {
                        oxide_ui::icons::chevron_down()
                    } else {
                        oxide_ui::icons::chevron_right()
                    };
                    icon(cx, chev, x, 12.0, ICON_SUBTLE);
                    x += 12.0 + 8.0;
                    if matches!(row.kind, RowKind::Folder { .. }) {
                        icon(cx, oxide_ui::icons::folder(), x, 14.0, ICON_SUBTLE);
                        x += 14.0 + 8.0;
                    }
                }
                RowKind::Tag { .. } => {
                    icon(cx, oxide_ui::icons::vcs_tag(), x, 14.0, 1.0);
                    x += 14.0 + 8.0;
                }
                RowKind::Branch {
                    current, favorite, ..
                } => {
                    // The icon slot: the current branch's mark, else the
                    // star (filled for a favorite; on hover an outline in
                    // place of the branch icon).
                    let slot = x + 1.0;
                    if *current {
                        icon(cx, oxide_ui::icons::vcs_current_branch(), slot, 14.0, 1.0);
                    } else if *favorite {
                        icon(cx, oxide_ui::icons::vcs_favorite(), slot, 14.0, 1.0);
                    } else if self.hover == Some(i) {
                        icon(cx, oxide_ui::icons::vcs_not_favorite(), slot, 14.0, 1.0);
                    } else {
                        icon(cx, oxide_ui::icons::vcs_branch(), slot, 14.0, ICON_SUBTLE);
                    }
                    x += 16.0 + 8.0;
                }
                RowKind::Separator => {}
            }
            // The right side of branch and tag rows: the chevron, the
            // upstream before it.
            if matches!(row.kind, RowKind::Branch { .. } | RowKind::Tag { .. }) {
                let cx_ = right - 10.0;
                icon(cx, oxide_ui::icons::chevron_right(), cx_, 10.0, ICON_FAINT);
                label_end = cx_ - 8.0;
                if let Some(u) = &sh.upstream {
                    let max = r.w * 0.35;
                    let w = (u.width / scale).min(max);
                    let ux = label_end - w;
                    cx.scene.push_clip(Rect::new(ux, r.y, w, r.h));
                    cx.text.paint_line(cx.scene, u, (ux, mid(u.height / scale)));
                    cx.scene.pop_clip();
                    label_end = ux - 8.0;
                }
            }
            // After the name: the badge and the counts, in what's left.
            let mut tail = 0.0;
            if let Some(bd) = &sh.badge {
                tail += 8.0 + bd.width / scale + 10.0;
            }
            if let RowKind::Branch { ahead, behind, .. } = &row.kind {
                let n = u32::from(*behind > 0) + u32::from(*ahead > 0);
                if n > 0 {
                    tail += 8.0
                        + sh.counts
                            .iter()
                            .map(|c| 12.0 + 1.0 + c.width / scale)
                            .sum::<f32>()
                        + (n - 1) as f32 * 3.0;
                }
            }
            let name_w = (sh.label.width / scale).min((label_end - x - tail).max(0.0));
            // Matched characters on OpenIDEA's search-match background.
            for m in &row.matched {
                let a = sh.label.x_for_byte(m.start) / scale;
                let e = sh.label.x_for_byte(m.end) / scale;
                if a < name_w {
                    let lh = sh.label.height / scale;
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(x + a, mid(lh), (e.min(name_w) - a).max(0.0), lh),
                            MATCH_BG.get(),
                        )
                        .rounded(3.0),
                    );
                }
            }
            cx.scene.push_clip(Rect::new(x, r.y, name_w, r.h));
            cx.text
                .paint_line(cx.scene, &sh.label, (x, mid(sh.label.height / scale)));
            cx.scene.pop_clip();
            x += name_w;
            if let Some(bd) = &sh.badge {
                x += 8.0;
                let w = bd.width / scale + 10.0;
                let h = 15.0;
                cx.scene.quad(
                    Quad::fill(Rect::new(x, mid(h), w, h), ACCENT.with_alpha(0.16)).rounded(4.0),
                );
                cx.text
                    .paint_line(cx.scene, bd, (x + 5.0, mid(bd.height / scale)));
                x += w;
            }
            if let RowKind::Branch { ahead, behind, .. } = &row.kind {
                let mut counts = sh.counts.iter();
                let mut first = true;
                for (n, ic) in [
                    (*behind, oxide_ui::icons::vcs_incoming()),
                    (*ahead, oxide_ui::icons::vcs_outgoing()),
                ] {
                    if n == 0 {
                        continue;
                    }
                    x += if first { 8.0 } else { 3.0 };
                    first = false;
                    icon(cx, ic, x, 12.0, 1.0);
                    x += 12.0 + 1.0;
                    if let Some(c) = counts.next() {
                        cx.text.paint_line(cx.scene, c, (x, mid(c.height / scale)));
                        x += c.width / scale;
                    }
                }
            }
        }
        if s.rows.is_empty() {
            let l = cx.text.shape_line(
                "No matching branches",
                &[],
                FAINT.get(),
                &ui_style(13.0),
                scale,
            );
            let b = self.bounds;
            cx.text.paint_line(
                cx.scene,
                &l,
                (
                    b.x + (b.w - l.width / scale) / 2.0,
                    b.y + (b.h - l.height / scale) / 2.0,
                ),
            );
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let at = |s: &Shared, pos: (f32, f32), b: Rect| s.row_at(pos.1 - b.y);
        match event {
            Event::MouseMoved { pos } => {
                let s = self.shared.borrow();
                let i = at(&s, *pos, self.bounds).filter(|&i| s.rows[i].selectable());
                drop(s);
                if i != self.hover {
                    self.hover = i;
                    if let Some(i) = i {
                        self.shared.borrow_mut().reqs.push(Req::Hover(i));
                    }
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                false
            }
            Event::MouseDown { pos, .. } => {
                let s = self.shared.borrow();
                let Some(i) = at(&s, *pos, self.bounds).filter(|&i| s.rows[i].selectable()) else {
                    return true;
                };
                let r = self.row_rect(&s, i);
                let req = match &s.rows[i].kind {
                    RowKind::Branch {
                        name,
                        current: false,
                        depth,
                        ..
                    } if {
                        let st = star_rect(r, *depth);
                        pos.0 >= st.x && pos.0 < st.x + st.w
                    } =>
                    {
                        Req::Favorite(name.clone())
                    }
                    _ => Req::Click(i, r),
                };
                drop(s);
                self.shared.borrow_mut().reqs.push(req);
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ListBox);
        cx.node.set_label("Branches");
    }

    oxide_ui::impl_as_any!();
}

/// What the workbench must do, from the popup.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Run(Act),
    Op(Op),
    Fetch,
    /// The memory changed (save it).
    Remember,
}

/// A branch's open submenu: its overlay, choice and items' operations.
type Submenu = (WidgetId, Rc<Cell<Option<usize>>>, Vec<Op>);

/// The open popup.
pub struct BranchesPopup {
    pub overlay: WidgetId,
    field: WidgetId,
    list: WidgetId,
    scroll: WidgetId,
    shared: Rc<RefCell<Shared>>,
    /// A branch's submenu, its overlay, choice and items.
    submenu: Option<Submenu>,
    options: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// The branches it was built from.
    built_for: Option<oxide_vcs::Branches>,
    /// The user moved the selection since the query last changed.
    moved: bool,
    /// What the system can do with them.
    pub can: model::Offers,
}

impl BranchesPopup {
    /// Open under `anchor` (the branch widget, window px).
    pub fn open(tree: &mut WidgetTree, anchor: Rect, memory: &Memory) -> Self {
        let shared: Rc<RefCell<Shared>> = Rc::default();
        let width = memory.size.map_or(WIDTH, |s| s.0.max(280.0));
        let overlay = tree.show_overlay(
            BranchesBox {
                shared: shared.clone(),
                width,
            },
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 4.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        // A dropdown: scaling and fading in and out (D-1139).
        tree.animate_overlay(overlay);
        // The search row: the field, Fetch, Options.
        let pad = |v: f32| LengthPercentage::length(v);
        let row = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                flex_shrink: 0.0,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad(4.0),
                    height: pad(0.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(4.0),
                    right: pad(6.0),
                    top: pad(6.0),
                    bottom: pad(6.0),
                },
                ..Default::default()
            }),
        );
        let field_box = tree.add_child(
            row,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let s = shared.clone();
        let p = shared.clone();
        let field = tree.add_child(
            field_box,
            SearchField::new("Search branches and actions")
                .bare()
                .on_change(move |_, text| {
                    let mut s = s.borrow_mut();
                    s.query = text.to_string();
                    s.query_changed = true;
                })
                // → at the text's end opens what's selected; ← at its
                // start closes an open group (OpenIDEA's).
                .pass_through(move |a, caret| {
                    let s = p.borrow();
                    let row = s.active.and_then(|i| s.rows.get(i));
                    if *a == actions::MOVE_RIGHT {
                        caret.at_end
                            && !caret.selection
                            && row.is_some_and(|r| {
                                matches!(
                                    r.kind,
                                    RowKind::Branch { .. }
                                        | RowKind::Tag { .. }
                                        | RowKind::Group { .. }
                                        | RowKind::Folder { .. }
                                )
                            })
                    } else if *a == actions::MOVE_LEFT {
                        caret.at_start
                            && !caret.selection
                            && s.query.trim().is_empty()
                            && row.is_some_and(|r| {
                                matches!(
                                    r.kind,
                                    RowKind::Group { expanded: true, .. }
                                        | RowKind::Folder { expanded: true, .. }
                                )
                            })
                    } else {
                        *a == actions::MOVE_TO_BEGINNING_OF_DOCUMENT
                            || *a == actions::MOVE_TO_END_OF_DOCUMENT
                    }
                }),
        );
        let b = shared.clone();
        tree.add_child(
            row,
            IconBar::new(vec![
                (oxide_ui::icons::vcs_fetch().clone(), "Fetch".into()),
                (
                    oxide_ui::icons::general_settings().clone(),
                    "Options".into(),
                ),
            ])
            .on_click(move |cx, i| {
                b.borrow_mut().reqs.push(if i == 0 {
                    Req::Fetch
                } else {
                    Req::Options(cx.bounds())
                });
            }),
        );
        tree.add_child(overlay, oxide_ui::kit::widgets::Hairline(BORDER.into()));
        // The list, 4 px above and below its rows, scrolling.
        let list_host = tree.add_child(
            overlay,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad(0.0),
                    right: pad(0.0),
                    top: pad(4.0),
                    bottom: pad(4.0),
                },
                ..Default::default()
            }),
        );
        let (scroll, doc) = scroll_view(tree, list_host, Style::default());
        let list = tree.add_child(
            doc,
            BranchList {
                shared: shared.clone(),
                shaped: Vec::new(),
                shaped_for: (u64::MAX, 0.0),
                hover: None,
                bounds: Rect::default(),
            },
        );
        tree.set_focus(Some(field));
        Self {
            overlay,
            field,
            list,
            scroll,
            shared,
            submenu: None,
            options: None,
            built_for: None,
            moved: false,
            can: model::Offers::ALL,
        }
    }

    pub fn is_open(&self, tree: &WidgetTree) -> bool {
        tree.is_overlay(self.overlay)
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        self.close_menus(tree);
        tree.close_overlay(self.overlay);
    }

    fn close_menus(&mut self, tree: &mut WidgetTree) {
        if let Some((o, ..)) = self.submenu.take() {
            tree.close_overlay(o);
        }
        if let Some((o, _)) = self.options.take() {
            tree.close_overlay(o);
        }
    }

    /// Rebuild the rows from the branches, the memory and the query.
    fn rebuild(
        &mut self,
        tree: &mut WidgetTree,
        b: &oxide_vcs::Branches,
        memory: &Memory,
        conflicts: bool,
    ) {
        let query = self.shared.borrow().query.clone();
        let rows = model::rows(&model::Input {
            branches: b,
            memory,
            query: &query,
            conflicts,
        });
        let mut s = self.shared.borrow_mut();
        let keep = s.active.and_then(|i| s.rows.get(i)).map(key_of);
        s.set_rows(rows);
        s.active = if s.query_changed || !self.moved {
            model::preferred(&s.rows, &query)
        } else {
            keep.and_then(|k| s.rows.iter().position(|r| key_of(r) == k))
                .or_else(|| model::preferred(&s.rows, &query))
        };
        if s.query_changed {
            self.moved = false;
        }
        s.query_changed = false;
        // OpenIDEA's height: min(440, max(3 rows, the rows)).
        let h = LIST_MAX.min((row_h() * 3.0).max(s.height));
        drop(s);
        if let Some(p) = tree
            .parent(self.scroll)
            .and_then(|host| tree.get_mut::<Panel>(host))
        {
            p.style.size.height = Dimension::length(h + 8.0);
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        tree.set_needs_layout();
        let _ = tree.get_mut::<BranchList>(self.list);
    }

    /// Each frame: apply what was asked; what the workbench must do.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        b: &oxide_vcs::Branches,
        memory: &mut Memory,
        conflicts: bool,
    ) -> Vec<Outcome> {
        let mut out = Vec::new();
        // A submenu choice: close everything, then do it.
        if let Some((_, chosen, ops)) = &self.submenu
            && let Some(i) = chosen.take()
            && let Some(op) = ops.get(i).cloned()
        {
            self.close(tree);
            out.push(Outcome::Op(op));
            return out;
        }
        if let Some((_, chosen)) = &self.options
            && let Some(i) = chosen.take()
        {
            match i {
                0 => memory.group_by_prefix = !memory.group_by_prefix,
                1 => memory.show_recent = !memory.show_recent,
                _ => memory.show_tags = !memory.show_tags,
            }
            if let Some((o, _)) = self.options.take() {
                tree.close_overlay(o);
            }
            out.push(Outcome::Remember);
            self.built_for = None;
        }
        if self
            .submenu
            .as_ref()
            .is_some_and(|(o, ..)| !tree.contains(*o))
        {
            self.submenu = None;
            tree.set_focus(Some(self.field));
        }
        let reqs = std::mem::take(&mut self.shared.borrow_mut().reqs);
        let changed_query = self.shared.borrow().query_changed;
        if self.built_for.as_ref() != Some(b) || changed_query {
            self.built_for = Some(b.clone());
            self.rebuild(tree, b, memory, conflicts);
        }
        for r in reqs {
            match r {
                Req::Move(d) => self.step(tree, d, false),
                Req::Page(d) => self.step(tree, d * PAGE as i32, true),
                Req::Home => self.select(tree, self.first_selectable()),
                Req::End => self.select(tree, self.last_selectable()),
                Req::Hover(i) => {
                    let mut s = self.shared.borrow_mut();
                    if s.active != Some(i) {
                        s.active = Some(i);
                        self.moved = true;
                    }
                }
                Req::Close => {
                    self.close(tree);
                    return out;
                }
                Req::Copy => {
                    let s = self.shared.borrow();
                    let name = s.active.and_then(|i| match &s.rows.get(i)?.kind {
                        RowKind::Branch { name, .. } | RowKind::Tag { name } => Some(name.clone()),
                        _ => None,
                    });
                    if let Some(n) = name {
                        oxide_ui::clipboard::set(&n);
                    }
                }
                Req::Enter => {
                    let i = self.shared.borrow().active;
                    if let Some(i) = i {
                        let rect = self.rect_of(tree, i);
                        out.extend(self.activate(tree, i, rect, b, memory, conflicts));
                    }
                }
                Req::Click(i, rect) => {
                    self.shared.borrow_mut().active = Some(i);
                    out.extend(self.activate(tree, i, rect, b, memory, conflicts));
                }
                Req::Right => {
                    let i = self.shared.borrow().active;
                    if let Some(i) = i {
                        let kind = self.shared.borrow().rows[i].kind.clone();
                        match kind {
                            RowKind::Group {
                                expanded: false, ..
                            }
                            | RowKind::Folder {
                                expanded: false, ..
                            } => {
                                out.extend(self.toggle(tree, i, b, memory, conflicts));
                            }
                            RowKind::Branch { .. } | RowKind::Tag { .. } => {
                                let rect = self.rect_of(tree, i);
                                self.open_submenu(tree, i, rect, b, memory);
                            }
                            _ => {}
                        }
                    }
                }
                Req::Left => {
                    let i = self.shared.borrow().active;
                    if let Some(i) = i {
                        out.extend(self.toggle(tree, i, b, memory, conflicts));
                    }
                }
                Req::Favorite(name) => {
                    memory.toggle_favorite(&name, b);
                    out.push(Outcome::Remember);
                    self.rebuild(tree, b, memory, conflicts);
                }
                Req::Fetch => {
                    self.close(tree);
                    out.push(Outcome::Fetch);
                    return out;
                }
                Req::Options(at) => {
                    self.close_menus(tree);
                    let chosen: Rc<Cell<Option<usize>>> = Rc::default();
                    let check = |on: bool, title: &str, id: usize| {
                        let r = MenuRow::new(title, id);
                        MenuEntry::from(if on {
                            r.icon(oxide_ui::icons::actions_checked())
                        } else {
                            r
                        })
                    };
                    let mut rows = vec![
                        check(memory.group_by_prefix, "Group by Prefix", 0),
                        check(memory.show_recent, "Show Recent Branches", 1),
                    ];
                    if !b.tags.is_empty() {
                        rows.push(check(memory.show_tags, "Show Tags", 2));
                    }
                    let o =
                        ContextMenu::show(tree, rows, (at.x, at.y + at.h + 2.0), chosen.clone());
                    // The popup's own: a click in it doesn't dismiss the
                    // popup (which would drop the choice).
                    tree.set_overlay_owner(o, self.overlay);
                    self.options = Some((o, chosen));
                }
            }
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        out
    }

    fn rect_of(&self, tree: &mut WidgetTree, i: usize) -> Rect {
        let f = tree.frame(self.list);
        let s = self.shared.borrow();
        Rect::new(
            f.x + INSET,
            f.y + s.tops[i],
            f.w - 2.0 * INSET,
            height_of(&s.rows[i]),
        )
    }

    fn first_selectable(&self) -> Option<usize> {
        self.shared.borrow().rows.iter().position(Row::selectable)
    }

    fn last_selectable(&self) -> Option<usize> {
        self.shared.borrow().rows.iter().rposition(Row::selectable)
    }

    fn select(&mut self, tree: &mut WidgetTree, i: Option<usize>) {
        let Some(i) = i else { return };
        self.shared.borrow_mut().active = Some(i);
        self.moved = true;
        let r = self.rect_of(tree, i);
        tree.reveal_rect(self.list, r);
    }

    /// Up or down `by` selectable rows, wrapping (paging stops at the
    /// ends).
    fn step(&mut self, tree: &mut WidgetTree, by: i32, page: bool) {
        let s = self.shared.borrow();
        let sel: Vec<usize> = (0..s.rows.len())
            .filter(|&i| s.rows[i].selectable())
            .collect();
        if sel.is_empty() {
            return;
        }
        let at = s
            .active
            .and_then(|a| sel.iter().position(|&x| x == a))
            .unwrap_or(0) as i32;
        drop(s);
        let n = sel.len() as i32;
        let to = if page {
            (at + by).clamp(0, n - 1)
        } else {
            (at + by).rem_euclid(n)
        };
        self.select(tree, Some(sel[to as usize]));
    }

    fn toggle(
        &mut self,
        tree: &mut WidgetTree,
        i: usize,
        b: &oxide_vcs::Branches,
        memory: &mut Memory,
        conflicts: bool,
    ) -> Vec<Outcome> {
        let s = self.shared.borrow();
        if !s.query.trim().is_empty() {
            return Vec::new();
        }
        let Some((key, open)) = model::toggle_key(&s.rows[i]) else {
            return Vec::new();
        };
        drop(s);
        memory.expanded.insert(key, !open);
        self.rebuild(tree, b, memory, conflicts);
        vec![Outcome::Remember]
    }

    fn activate(
        &mut self,
        tree: &mut WidgetTree,
        i: usize,
        rect: Rect,
        b: &oxide_vcs::Branches,
        memory: &mut Memory,
        conflicts: bool,
    ) -> Vec<Outcome> {
        let kind = self.shared.borrow().rows[i].kind.clone();
        match kind {
            RowKind::Action { act, .. } => {
                self.close(tree);
                vec![Outcome::Run(act)]
            }
            RowKind::Group { .. } | RowKind::Folder { .. } => {
                self.toggle(tree, i, b, memory, conflicts)
            }
            RowKind::Branch { .. } | RowKind::Tag { .. } => {
                self.open_submenu(tree, i, rect, b, memory);
                Vec::new()
            }
            RowKind::Separator => Vec::new(),
        }
    }

    /// Row `i`'s submenu, beside the popup at the row (OpenIDEA's
    /// `right-start`, 2 px off).
    fn open_submenu(
        &mut self,
        tree: &mut WidgetTree,
        i: usize,
        rect: Rect,
        b: &oxide_vcs::Branches,
        memory: &Memory,
    ) {
        self.close_menus(tree);
        let kind = self.shared.borrow().rows[i].kind.clone();
        let items = model::menu_for(self.can, &kind, b, memory);
        let mut ops = Vec::new();
        let entries: Vec<MenuEntry> = items
            .into_iter()
            .map(|m| match m {
                MenuItem::Separator => MenuEntry::Separator,
                MenuItem::Item {
                    title,
                    icon,
                    enabled,
                    danger,
                    op,
                } => {
                    let mut r = MenuRow::new(title, ops.len()).enabled(enabled);
                    if let Some(ic) = icon {
                        r = r.icon(icon_of(ic));
                    }
                    if danger {
                        r = r.danger();
                    }
                    ops.push(op);
                    r.into()
                }
            })
            .collect();
        let pf = tree.frame(self.overlay);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let o = ContextMenu::show_from_list(
            tree,
            entries,
            (pf.x + pf.w + 2.0, rect.y - 4.0),
            chosen.clone(),
        );
        // The popup's own: a click in it doesn't dismiss the popup, which
        // would leave the submenu open and drop its choice.
        tree.set_overlay_owner(o, self.overlay);
        self.submenu = Some((o, chosen, ops));
    }
}

/// What identifies a row across rebuilds (to keep it selected).
fn key_of(r: &Row) -> String {
    match &r.kind {
        RowKind::Action { label, .. } => format!("a:{label}"),
        RowKind::Group { group, .. } => format!("g:{}", group.title()),
        RowKind::Folder { key, .. } => key.clone(),
        RowKind::Branch { name, group, .. } => format!("b:{}:{name}", group.title()),
        RowKind::Tag { name } => format!("t:{name}"),
        RowKind::Separator => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_vcs::BranchRef;
    use winit::event::MouseButton;

    fn branches() -> oxide_vcs::Branches {
        let local = |n: &str| BranchRef {
            name: n.into(),
            commit: "c".into(),
            ..Default::default()
        };
        oxide_vcs::Branches {
            current: Some("main".into()),
            refs: vec![local("main"), local("feat/login"), local("dev")],
            ..Default::default()
        }
    }

    fn active_label(p: &BranchesPopup) -> String {
        let s = p.shared.borrow();
        s.active
            .map(|i| s.rows[i].label().to_string())
            .unwrap_or_default()
    }

    /// Opened: the first action selected, the field focused. Typing
    /// filters and selects the best match; ↓/↑ wrap; → opens a branch's
    /// submenu, whose choice comes back as an operation; Escape closes.
    #[test]
    fn keys_drive_the_popup() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let mut memory = Memory::default();
        let b = branches();
        let mut p = BranchesPopup::open(&mut tree, Rect::new(10.0, 10.0, 100.0, 30.0), &memory);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(p.sync(&mut tree, &b, &mut memory, false).is_empty());
        assert_eq!(active_label(&p), "Update Project…");
        assert_eq!(tree.focused(), Some(p.field));
        // ↑ from the first row wraps to the last.
        tree.perform_action(&actions::MOVE_UP);
        p.sync(&mut tree, &b, &mut memory, false);
        assert_eq!(active_label(&p), "dev");
        // Typing: the branch matched, its submenu with →.
        if let Some(f) = tree.get_mut::<SearchField>(p.field) {
            f.set_text("logi");
        }
        p.shared.borrow_mut().query = "logi".into();
        p.shared.borrow_mut().query_changed = true;
        p.sync(&mut tree, &b, &mut memory, false);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert_eq!(active_label(&p), "login");
        tree.perform_action(&actions::MOVE_TO_END_OF_LINE);
        tree.perform_action(&actions::MOVE_RIGHT);
        p.sync(&mut tree, &b, &mut memory, false);
        let (_, chosen, ops) = p.submenu.as_ref().expect("a submenu");
        assert_eq!(
            ops[0],
            Op::Checkout {
                name: "feat/login".into(),
                remote: false,
                tag: false
            }
        );
        chosen.set(Some(0));
        let out = p.sync(&mut tree, &b, &mut memory, false);
        assert!(matches!(&out[..], [Outcome::Op(Op::Checkout { .. })]));
        assert!(!p.is_open(&tree), "closed before the operation runs");
        // Escape closes; Enter on an action runs it.
        let mut p = BranchesPopup::open(&mut tree, Rect::new(10.0, 10.0, 100.0, 30.0), &memory);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        p.sync(&mut tree, &b, &mut memory, false);
        tree.perform_action(&actions::INSERT_NEWLINE);
        let out = p.sync(&mut tree, &b, &mut memory, false);
        assert_eq!(out, [Outcome::Run(Act::UpdateProject)]);
        let mut p = BranchesPopup::open(&mut tree, Rect::new(10.0, 10.0, 100.0, 30.0), &memory);
        p.sync(&mut tree, &b, &mut memory, false);
        tree.perform_action(&actions::CANCEL);
        p.sync(&mut tree, &b, &mut memory, false);
        assert!(!p.is_open(&tree));
    }

    /// Clicked: a branch's row opens its submenu, and a click on Update
    /// in it keeps the popup open until its choice is read (the submenu
    /// is the popup's own), then closes both and updates.
    #[test]
    fn clicks_choose_in_a_branchs_submenu() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        // A frame: laid out and drawn (where the list learns its bounds).
        let mut frame = |tree: &mut WidgetTree| {
            tree.layout((1200.0, 800.0), 1.0, &mut text);
            tree.paint(&mut scene, &mut text);
        };
        let mut memory = Memory::default();
        let b = branches();
        let mut p = BranchesPopup::open(&mut tree, Rect::new(10.0, 10.0, 100.0, 30.0), &memory);
        frame(&mut tree);
        p.sync(&mut tree, &b, &mut memory, false);
        frame(&mut tree);
        let i = p
            .shared
            .borrow()
            .rows
            .iter()
            .position(|r| matches!(&r.kind, RowKind::Branch { name, .. } if name == "main"))
            .expect("main's row");
        let r = p.rect_of(&mut tree, i);
        let click = |tree: &mut WidgetTree, at: (f32, f32)| {
            tree.mouse_down(at, MouseButton::Left, 1);
            tree.mouse_up(at, MouseButton::Left);
        };
        click(&mut tree, (r.x + r.w / 2.0, r.y + r.h / 2.0));
        p.sync(&mut tree, &b, &mut memory, false);
        frame(&mut tree);
        let menu = p.submenu.as_ref().expect("main's submenu").0;
        // Update's row: the menu's padding, then the rows above it.
        let kind = p.shared.borrow().rows[i].kind.clone();
        let mut y = 6.0;
        for m in model::menu(&kind, &b, &memory) {
            match m {
                MenuItem::Separator => y += 9.0,
                MenuItem::Item {
                    op: Op::Update { .. },
                    ..
                } => break,
                MenuItem::Item { .. } => y += 24.0,
            }
        }
        let f = tree.frame(menu);
        click(&mut tree, (f.x + f.w / 2.0, f.y + y + 12.0));
        assert!(p.is_open(&tree), "a click in the submenu keeps the popup");
        let out = p.sync(&mut tree, &b, &mut memory, false);
        assert_eq!(
            out,
            [Outcome::Op(Op::Update {
                name: "main".into(),
                current: true
            })]
        );
        assert!(!p.is_open(&tree));
        assert!(!tree.is_overlay(menu), "the submenu closed with it");
    }
}
