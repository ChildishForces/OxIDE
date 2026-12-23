//! The diff viewer (D-153, D-297), as IntelliJ's.
//!
//! - **Side by side:** the old version on the left (read-only), the new one
//!   on the right (the live document, editable, when it's the working
//!   copy), a divider joining each change on both sides; or **unified**:
//!   one read-only pane, each change's old lines then its new ones, two
//!   columns of line numbers.
//! - Changed lines are tinted (green added, blue modified, red removed) and
//!   what changed within modified lines brighter: by words, characters, or
//!   not at all (whole lines).
//! - A **toolbar**: previous and next difference (also ⇧F7 and F7), "2 of 4
//!   differences", the view, whitespace (compared exactly, trimmed, or
//!   ignored) and highlighting, and Collapse Unchanged.
//! - **Unchanged stretches collapse** to one row ("⋯ 23 unchanged lines"),
//!   four lines of context kept round each change; a click opens one, in
//!   both panes.
//! - The **scrollbars** mark where the changes are; the diff opens at the
//!   first one.
//! - On an editable right side, the divider's **»** puts a change back as
//!   it was (one undo step).
//! - Scrolling either side scrolls the other so changes stay level; the
//!   diff updates as you type.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_git::{LineChange, LineChangeKind};
use oxide_render::{Color, Quad, Rect};
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{IconBar, Label, Panel, PopUpButton, Toggle};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme::{self, Paint, Token};

const ADDED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_ADDED;
const MODIFIED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_MODIFIED;
const DELETED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_DELETED;
/// The words that changed within a modified line, brighter.
const MODIFIED_WORD: oxide_ui::theme::Token = oxide_ui::theme::DIFF_MODIFIED_WORD;
/// In the unified view: a modified change's old lines and new ones, and
/// their changed words.
const REMOVED_WORD: oxide_ui::theme::Token = oxide_ui::theme::DIFF_REMOVED_WORD;
const ADDED_WORD: oxide_ui::theme::Token = oxide_ui::theme::DIFF_ADDED_WORD;
/// The scrollbar's marks for each kind of change.
const STRIPE_ADDED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_STRIPE_ADDED;
const STRIPE_MODIFIED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_STRIPE_MODIFIED;
const STRIPE_DELETED: oxide_ui::theme::Token = oxide_ui::theme::DIFF_STRIPE_DELETED;
const DIVIDER: f32 = 30.0;
/// Lines of context kept round each change when unchanged ones collapse.
/// Lines kept around each change when unchanged ones collapse (S19's
/// setting, IntelliJ's "Context lines"; 4 by default).
static CONTEXT_LINES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(4);

pub fn set_context_lines(n: usize) {
    CONTEXT_LINES.store(n.min(50), std::sync::atomic::Ordering::Relaxed);
}

fn context() -> usize {
    CONTEXT_LINES.load(std::sync::atomic::Ordering::Relaxed)
}

fn tint(kind: LineChangeKind) -> Token {
    match kind {
        LineChangeKind::Added => ADDED,
        LineChangeKind::Modified => MODIFIED,
        LineChangeKind::Deleted => DELETED,
    }
}

fn stripe(kind: LineChangeKind) -> Token {
    match kind {
        LineChangeKind::Added => STRIPE_ADDED,
        LineChangeKind::Modified => STRIPE_MODIFIED,
        LineChangeKind::Deleted => STRIPE_DELETED,
    }
}

/// Side by side or one pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    SideBySide,
    Unified,
}

/// How whitespace counts when comparing lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whitespace {
    Exact,
    /// Ignoring it at lines' ends.
    Trim,
    /// Ignoring all of it.
    Ignore,
    /// Ignoring all of it and lines that are empty (S19).
    IgnoreEmpty,
}

/// What's highlighted inside modified lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granularity {
    Words,
    Chars,
    /// Nothing more than the lines.
    Lines,
    /// Words, a modified block's lines compared one by one (S19,
    /// IntelliJ's Highlight split changes).
    Split,
    /// No highlighting at all (S19, Do not highlight).
    None,
}

/// What the toolbar and divider asked for since the last sync.
#[derive(Default)]
struct Requests {
    next: bool,
    prev: bool,
    /// Changes to put back (the divider's »), by index.
    revert: Vec<usize>,
    mode: Option<ViewMode>,
    whitespace: Option<Whitespace>,
    granularity: Option<Granularity>,
    collapse: Option<bool>,
    /// The gear (S24): the diff's settings menu.
    gear: bool,
}

/// The diff viewer's own settings (S24, IntelliJ's diff gear): one
/// scroll for both panes, and what the panes show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffOptions {
    pub sync_scroll: bool,
    pub line_numbers: bool,
    pub whitespace: bool,
    pub soft_wrap: bool,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            sync_scroll: true,
            line_numbers: true,
            whitespace: false,
            soft_wrap: false,
        }
    }
}

/// A change's lines on each side, in content px (rows × line height):
/// (left top, left bottom, right top, right bottom), its colour, and
/// whether it has buttons.
pub(crate) type Band = (f32, f32, f32, f32, Color, bool);

/// Which side of a divider its buttons sit on, at each change's top: the
/// left (», a diff's Revert or a merge taking yours) or the right (« a
/// merge taking theirs; D-308).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArrowSide {
    Left,
    Right,
}

/// A divider's buttons: where, their tooltips, whether there's an ×
/// (ignore) under each arrow, and what a click does (the change's index,
/// and whether it was the ×).
pub(crate) struct Arrows {
    pub side: ArrowSide,
    pub tip: &'static str,
    pub ignore: bool,
    pub on_click: Rc<dyn Fn(usize, bool)>,
}

/// Between the panes: each change joined from its lines on the left to its
/// lines on the right; with `arrows`, buttons at each change's top (a
/// diff's » puts it back on an editable right side).
pub(crate) struct Divider {
    pub bands: Vec<Band>,
    /// Each pane's scroll and the y of its first line (window px).
    pub left: (f32, f32),
    pub right: (f32, f32),
    pub line: f32,
    arrows_on: Option<Arrows>,
    /// The buttons drawn: change, whether it's the ×, where (for clicks
    /// and accessibility).
    arrows: Vec<(usize, bool, Rect)>,
    hover: Option<(usize, bool)>,
    /// The left pane's line numbers, drawn here against the bands as
    /// IntelliJ's (D-300): each visible row's y (left content px), number,
    /// and tint if it's changed; the column's width and the numbers'
    /// style.
    numbers: Vec<(f32, String, Option<Color>)>,
    numbers_w: f32,
    number_style: Option<oxide_render::TextStyle>,
    /// A commit diff's checkboxes (D-653): each change's, and its lines'
    /// when it's partly in or the mouse is over it.
    pub checks: Option<Checks>,
    check_rects: Vec<(usize, CheckLine, Rect)>,
    hover_band: Option<usize>,
}

/// A commit diff's checkboxes (D-653): each change's tick, its old and
/// new lines' (whether each is in), and what a click does (the change,
/// and the line: whether it's a new one, and which).
pub(crate) struct Checks {
    pub ticks: Vec<(crate::partial::Tick, Vec<bool>, Vec<bool>)>,
    pub on_click: OnCheck,
}

/// Which checkbox of a change: its own (`None`), or a line's (whether
/// it's a new line, and which).
pub(crate) type CheckLine = Option<(bool, usize)>;
/// What clicking a checkbox does: the change, and which of its boxes.
pub(crate) type OnCheck = Rc<dyn Fn(usize, CheckLine)>;

/// The checkboxes' room in the divider.
const CHECKS_W: f32 = 36.0;
const CHECK: f32 = 14.0;
const LINE_CHECK: f32 = 12.0;

impl Divider {
    /// A divider with `arrows` (or none), no numbers.
    pub(crate) fn new(arrows: Option<Arrows>) -> Self {
        Self {
            bands: Vec::new(),
            left: (0.0, 0.0),
            right: (0.0, 0.0),
            line: oxide_editor::LINE_HEIGHT,
            arrows_on: arrows,
            arrows: Vec::new(),
            hover: None,
            numbers: Vec::new(),
            numbers_w: 0.0,
            number_style: None,
            checks: None,
            check_rects: Vec::new(),
            hover_band: None,
        }
    }

    fn check_at(&self, pos: (f32, f32)) -> Option<(usize, CheckLine)> {
        self.check_rects
            .iter()
            .find(|(_, _, r)| {
                pos.0 >= r.x - 2.0
                    && pos.0 < r.x + r.w + 2.0
                    && pos.1 >= r.y - 2.0
                    && pos.1 < r.y + r.h + 2.0
            })
            .map(|c| (c.0, c.1))
    }

    /// The change whose rows `y` (window px) is level with, on either side.
    fn band_at(&self, y: f32) -> Option<usize> {
        let at = |(scroll, top): (f32, f32), v: f32| top + v - scroll;
        self.bands.iter().position(|&(lt, lb, rt, rb, ..)| {
            let (a, b) = (at(self.left, lt), at(self.left, lb.max(lt + self.line)));
            let (c, d) = (at(self.right, rt), at(self.right, rb.max(rt + self.line)));
            (y >= a && y < b) || (y >= c && y < d)
        })
    }

    /// The divider's width: the numbers, the bands, the checkboxes.
    fn width(&self) -> f32 {
        self.numbers_w + DIVIDER + if self.checks.is_some() { CHECKS_W } else { 0.0 }
    }

    fn arrow_at(&self, pos: (f32, f32)) -> Option<(usize, bool)> {
        self.arrows
            .iter()
            .find(|(_, _, r)| {
                pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
            })
            .map(|a| (a.0, a.1))
    }
}

/// One device pixel's column of a band at a time: solid where the band
/// covers it whole, and its edge pixels at the share of them the band
/// covers (four samples across the column), so the eased edges are smooth
/// rather than stepped (D-299). `left` and `right` are the band's top and
/// bottom at each side (window px); an empty side is a hairline.
pub(crate) fn band(cx: &mut DrawCx, b: Rect, left: (f32, f32), right: (f32, f32), color: Color) {
    let s = cx.scale;
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    // Top and bottom (device px) at `x` device px across.
    let width = b.w * s;
    let at = |x: f32| {
        let e = ease((x / width).clamp(0.0, 1.0));
        let top = (left.0 + (right.0 - left.0) * e) * s;
        let bottom = (left.1 + (right.1 - left.1) * e) * s;
        // A deletion's or insertion's side is a line, a device pixel thick.
        (top, bottom.max(top + 1.0))
    };
    const SAMPLES: usize = 4;
    let cols = width.ceil() as usize;
    for c in 0..cols {
        let xs: [(f32, f32); SAMPLES] =
            std::array::from_fn(|k| at(c as f32 + (k as f32 + 0.5) / SAMPLES as f32));
        let lo = xs.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let hi = xs.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        // Rows every sample covers whole: one solid quad.
        let solid_top = xs
            .iter()
            .map(|p| p.0)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        let solid_bottom = xs.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).floor();
        let x = b.x + c as f32 / s;
        if solid_bottom > solid_top {
            cx.scene.quad(Quad::fill(
                Rect::new(x, solid_top / s, 1.0 / s, (solid_bottom - solid_top) / s),
                color,
            ));
        }
        // The rest: each row at its coverage.
        let mut row = |r: f32| {
            let cover: f32 = xs
                .iter()
                .map(|&(t, bt)| ((r + 1.0).min(bt) - r.max(t)).max(0.0))
                .sum::<f32>()
                / SAMPLES as f32;
            if cover > 0.01 {
                cx.scene.quad(Quad::fill(
                    Rect::new(x, r / s, 1.0 / s, 1.0 / s),
                    color.with_alpha(color.a * cover.min(1.0)),
                ));
            }
        };
        let (top_end, bottom_start) = if solid_bottom > solid_top {
            (solid_top, solid_bottom)
        } else {
            (hi.ceil(), hi.ceil())
        };
        let mut r = lo.floor();
        while r < top_end {
            row(r);
            r += 1.0;
        }
        let mut r = bottom_start;
        while r < hi.ceil() {
            row(r);
            r += 1.0;
        }
    }
}

impl Widget for Divider {
    /// The pointing hand over an arrow or a checkbox.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        (self.arrow_at(pos).is_some() || self.check_at(pos).is_some())
            .then_some(winit::window::CursorIcon::Pointer)
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(self.width()),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let whole = cx.bounds();
        cx.scene.quad(Quad::fill(whole, theme::BG.get()));
        let y = |(scroll, top): (f32, f32), at: f32| top + at - scroll;
        // The left pane's numbers (D-300), its changed lines tinted through
        // them, right-aligned against the bands.
        if let Some(style) = &self.number_style {
            let s = cx.scale;
            for (at, number, tint) in &self.numbers {
                let ry = y(self.left, *at);
                if ry + self.line < whole.y || ry > whole.y + whole.h {
                    continue;
                }
                if let Some(t) = tint {
                    cx.scene.quad(Quad::fill(
                        Rect::new(whole.x, ry, self.numbers_w, self.line),
                        *t,
                    ));
                }
                let l = cx
                    .text
                    .shape_line(number, &[], theme::LINE_NUMBER.get(), style, s);
                let nx = whole.x + self.numbers_w - 8.0 - l.width / s;
                let ny = ((ry + (self.line - l.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, &l, (nx, ny));
            }
        }
        // A change with no lines on the left (an insertion) shows as a line
        // between its neighbours, through the numbers too (D-301), as the
        // pane draws it.
        for &(lt, lb, _, _, color, _) in &self.bands {
            if lb - lt < 0.5 {
                let ly = y(self.left, lt) - 1.0;
                if ly + 2.0 >= whole.y && ly <= whole.y + whole.h {
                    cx.scene.quad(Quad::fill(
                        Rect::new(whole.x, ly, self.numbers_w, 2.0),
                        color,
                    ));
                }
            }
        }
        let checks_w = if self.checks.is_some() { CHECKS_W } else { 0.0 };
        let b = Rect::new(
            whole.x + self.numbers_w,
            whole.y,
            DIVIDER + checks_w,
            whole.h,
        );
        self.arrows.clear();
        self.check_rects.clear();
        for (k, &(lt, lb, rt, rb, color, buttons)) in self.bands.iter().enumerate() {
            let (l0, l1) = (y(self.left, lt), y(self.left, lb));
            let (r0, r1) = (y(self.right, rt), y(self.right, rb));
            // (A placeholder, keeping indices: a merge's chunk not shown
            // on this side.)
            if color.a == 0.0 || l1.max(r1) < b.y || l0.min(r0) > b.y + b.h {
                continue;
            }
            // A band from the left's lines to the right's, eased across,
            // anti-aliased (D-299): quads are all the renderer draws.
            band(cx, b, (l0, l1), (r0, r1), color);
            // A commit diff's checkboxes (D-653): the change's at its top
            // on the right; its lines' beside each line, old ones by the
            // left, new ones by the right, when it's partly in or under
            // the mouse.
            if let Some(ch) = &self.checks
                && let Some((tick, olds, news)) = ch.ticks.get(k)
            {
                let line = self.line;
                let top = if r1 > r0 { r0 } else { l0 };
                let r = Rect::new(
                    b.x + b.w - CHECK - 3.0,
                    top + (line - CHECK) / 2.0,
                    CHECK,
                    CHECK,
                );
                draw_check(cx, r, *tick);
                self.check_rects.push((k, None, r));
                let lines_shown = *tick == crate::partial::Tick::Some || self.hover_band == Some(k);
                if lines_shown {
                    for (i, on) in olds.iter().enumerate() {
                        let y = l0 + i as f32 * line;
                        let r = Rect::new(
                            b.x + 24.0,
                            y + (line - LINE_CHECK) / 2.0,
                            LINE_CHECK,
                            LINE_CHECK,
                        );
                        draw_check(cx, r, tick_of(*on));
                        self.check_rects.push((k, Some((false, i)), r));
                    }
                    for (i, on) in news.iter().enumerate() {
                        let y = r0 + i as f32 * line;
                        let r = Rect::new(
                            b.x + b.w - CHECK - LINE_CHECK - 7.0,
                            y + (line - LINE_CHECK) / 2.0,
                            LINE_CHECK,
                            LINE_CHECK,
                        );
                        draw_check(cx, r, tick_of(*on));
                        self.check_rects.push((k, Some((true, i)), r));
                    }
                }
            }
            let Some(a) = self.arrows_on.as_ref().filter(|_| buttons) else {
                continue;
            };
            // At the change's top on its side: » (or «) and, for a merge,
            // × under it. A 16 px icon on a 20 px button (D-300; a 13 px
            // glyph was too small).
            let (top, x, icon) = match a.side {
                ArrowSide::Left => (l0, b.x + 2.0, oxide_ui::icons::revert_change()),
                ArrowSide::Right => (r0, b.x + b.w - 22.0, oxide_ui::icons::apply_change_left()),
            };
            let h = self.line.max(20.0);
            let r = Rect::new(x, top + (self.line - h) / 2.0, 20.0, h);
            let mut buttons = vec![(false, r, icon)];
            if a.ignore {
                let below = Rect::new(r.x, r.y + h, r.w, h);
                buttons.push((true, below, oxide_ui::icons::close_small()));
            }
            for (ignore, r, icon) in buttons {
                let lit = self.hover == Some((k, ignore));
                if lit {
                    cx.scene
                        .quad(Quad::fill(r, oxide_ui::theme::FILL_STRONG.get()).rounded(4.0));
                }
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    (r.x + 2.0, r.y + (r.h - 16.0) / 2.0),
                    16.0,
                    if lit { 1.0 } else { 0.75 },
                );
                self.arrows.push((k, ignore, r));
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseMoved { pos } => {
                let hover = self.arrow_at(*pos);
                if hover != self.hover {
                    self.hover = hover;
                    cx.set_needs_display();
                }
                // The change under the mouse shows its lines' checkboxes.
                if self.checks.is_some() {
                    let band = self.band_at(pos.1);
                    if band != self.hover_band {
                        self.hover_band = band;
                        cx.set_needs_display();
                    }
                }
                let on_check = self.check_at(*pos).is_some();
                hover.is_some() || on_check
            }
            Event::MouseExited => {
                let lit = self.hover.take().is_some();
                let band = self.hover_band.take().is_some();
                if lit || band {
                    cx.set_needs_display();
                }
                false
            }
            Event::MouseDown { pos, .. } => {
                if let (Some((k, line)), Some(ch)) = (self.check_at(*pos), &self.checks) {
                    (ch.on_click)(k, line);
                    cx.set_needs_display();
                    return true;
                }
                match (self.arrow_at(*pos), &self.arrows_on) {
                    (Some((k, ignore)), Some(a)) => {
                        (a.on_click)(k, ignore);
                        true
                    }
                    _ => false,
                }
            }
            Event::MouseUp { .. } => self.arrow_at((0.0, 0.0)).is_some(),
            _ => false,
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        if let Some((_, line)) = self.check_at(pos) {
            return Some(
                if line.is_some() {
                    "Include this line into commit"
                } else {
                    "Include into commit"
                }
                .to_string(),
            );
        }
        let (_, ignore) = self.arrow_at(pos)?;
        let a = self.arrows_on.as_ref()?;
        Some(if ignore { "Ignore" } else { a.tip }.to_string())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Splitter);
        let tip = self.arrows_on.as_ref().map_or("", |a| a.tip);
        if let Some(ch) = &self.checks {
            for (i, &(k, line, r)) in self.check_rects.iter().enumerate() {
                let mut n = accesskit::Node::new(accesskit::Role::CheckBox);
                let tick = ch
                    .ticks
                    .get(k)
                    .map_or(crate::partial::Tick::All, |t| match line {
                        None => t.0,
                        Some((false, j)) => tick_of(t.1.get(j).copied().unwrap_or(true)),
                        Some((true, j)) => tick_of(t.2.get(j).copied().unwrap_or(true)),
                    });
                n.set_label(match line {
                    None => format!("Include change {} into commit", k + 1),
                    Some((new, j)) => format!(
                        "Include {} line {} of change {} into commit",
                        if new { "new" } else { "old" },
                        j + 1,
                        k + 1
                    ),
                });
                n.set_toggled(match tick {
                    crate::partial::Tick::All => accesskit::Toggled::True,
                    crate::partial::Tick::Some => accesskit::Toggled::Mixed,
                    crate::partial::Tick::None => accesskit::Toggled::False,
                });
                n.set_bounds(cx.rect(r));
                n.add_action(accesskit::Action::Click);
                cx.add_virtual_child(1_000_000 + i as u32, n);
            }
        }
        for &(k, ignore, r) in &self.arrows {
            let mut n = accesskit::Node::new(accesskit::Role::Button);
            let what = if ignore { "Ignore" } else { tip };
            n.set_label(format!("{what}: change {}", k + 1));
            n.set_bounds(cx.rect(r));
            n.add_action(accesskit::Action::Click);
            cx.add_virtual_child((2 * k + usize::from(ignore)) as u32, n);
        }
    }

    oxide_ui::impl_as_any!();
}

/// A line's tick.
fn tick_of(on: bool) -> crate::partial::Tick {
    if on {
        crate::partial::Tick::All
    } else {
        crate::partial::Tick::None
    }
}

/// A checkbox, as the Commit window's: ticked, partly (–) or not.
fn draw_check(cx: &mut DrawCx, r: Rect, tick: crate::partial::Tick) {
    use crate::partial::Tick;
    if tick == Tick::None {
        cx.scene.quad(
            Quad::fill(r, theme::CHECKBOX.get())
                .rounded(3.0)
                .border(1.0, theme::CHECKBOX_BORDER.get()),
        );
        return;
    }
    cx.scene
        .quad(Quad::fill(r, theme::CHECKED.get()).rounded(3.0));
    let s = cx.scale;
    let mark = if tick == Tick::All { "✓" } else { "–" };
    let m = cx.text.shape_line(
        mark,
        &[],
        theme::TEXT_ON_ACCENT.get(),
        &oxide_ui::kit::widgets::ui_style(r.h - 3.0),
        s,
    );
    cx.text.paint_line(
        cx.scene,
        &m,
        (
            r.x + (r.w - m.width / s) / 2.0,
            r.y + (r.h - m.height / s) / 2.0,
        ),
    );
}

/// Parses a text on a worker (the workbench's syntax layer): what comes
/// back colours a pane, rows styled as they're drawn (D-299). `None` when
/// there's no grammar for it.
pub type Parser =
    Box<dyn Fn(ropey::Rope) -> Option<std::sync::mpsc::Receiver<oxide_syntax::SyntaxDoc>>>;

/// A commit diff's selection (D-653): what's left out of the file's
/// commit, shared with the workbench, and a count bumped on each change.
#[derive(Clone, Default)]
pub struct PartialChecks {
    pub selection: Rc<RefCell<crate::partial::Selection>>,
    pub version: Rc<std::cell::Cell<u64>>,
}

/// An open diff: its widgets, its options, and the texts' state.
pub struct DiffTab {
    pub container: WidgetId,
    left: WidgetId,
    right: WidgetId,
    divider: WidgetId,
    /// The side-by-side panes' row, and the unified pane.
    body: WidgetId,
    unified: WidgetId,
    counter: WidgetId,
    titles: (WidgetId, WidgetId),
    title_text: (String, String),
    old: String,
    /// The right side's version when last diffed (and the options then),
    /// and the scrolls synced.
    version: Option<u64>,
    scrolls: (f32, f32),
    /// The divider's view of the panes as last set: scrolls and tops.
    shown: Option<(f32, f32, f32, f32)>,
    changes: Vec<LineChange>,
    mode: ViewMode,
    whitespace: Whitespace,
    granularity: Granularity,
    collapse: bool,
    requests: Rc<RefCell<Requests>>,
    /// The unchanged stretches collapsed: (old lines, new lines), each
    /// pane's fold, and the folds' generations when last looked at.
    collapsed: Vec<(Range<usize>, Range<usize>)>,
    fold_gens: (u64, u64),
    /// Folds to make (once there's a diff to make them from).
    fold_pending: bool,
    /// The diff opened at its first change.
    opened: bool,
    /// The unified view: its lines' origins, the version and options it was
    /// made for, and its text's styler.
    unified_lines: Vec<UnifiedLine>,
    unified_for: Option<(u64, Whitespace, Granularity)>,
    parser: Option<Parser>,
    /// Parses under way, by the pane they colour.
    parsing: Vec<(WidgetId, std::sync::mpsc::Receiver<oxide_syntax::SyntaxDoc>)>,
    counter_text: String,
    /// The one scroll (D-300): wheel and trackpad scrolling from either
    /// pane (px), the position along the aligned layout (rows, at the
    /// panes' middle), its segments, and what they were made for.
    sink: Rc<std::cell::Cell<f32>>,
    v: f32,
    segs: Vec<Seg>,
    segs_for: Option<(u64, u64, u64)>,
    /// A commit diff's checkboxes (D-653): the selection, the changes by
    /// key as last diffed, and the selection's count when last shown.
    partial: Option<PartialChecks>,
    keyed: Rc<RefCell<Vec<(u64, LineChange)>>>,
    partial_seen: Option<u64>,
    /// The selection's count when the unified view's boxes were set.
    unified_checks_seen: Option<u64>,
    /// The file it shows (absolute), when it's a file's.
    pub file: Option<std::path::PathBuf>,
    /// A staging-area diff (D-655): `Some(true)` HEAD against the index
    /// (« unstages a change), `Some(false)` the index against the file («
    /// stages one); and the change asked for, by its lines on the right.
    stage: Option<bool>,
    stage_ask: Rc<RefCell<Option<usize>>>,
    stage_arrows: bool,
    /// A staging-area diff's index side, editable (D-657): its version
    /// last seen, and whether what's typed there isn't in the index yet.
    index_version: Option<u64>,
    index_unsaved: bool,
    /// The index pane's text when last seen (saved from here when the tab
    /// closes, its widgets gone).
    index_seen: String,
    /// The files this diff is one of (D-661: a commit's, a comparison's,
    /// the Commit window's) and which; ⌘⇧] and ⌘⇧[ go through them, and
    /// F7 past the last change asks for the next (`past_end`).
    pub chain: Option<(Rc<Vec<DiffSource>>, usize)>,
    pub past_end: Option<bool>,
    /// The toolbar (the review's buttons go in it, D-697).
    pub bar: WidgetId,
    /// A review of an agent's changes (D-697): the chat its notes go to,
    /// and its buttons (Add Note, Finish & Attach Notes).
    pub review: Option<(usize, WidgetId, WidgetId)>,
    /// The gear (S24), and whether its menu was asked for.
    gear: WidgetId,
    gear_asked: bool,
    /// Its settings as applied (S24).
    options: DiffOptions,
    /// Each side's revision (S24; the right's `None` when it's the working
    /// copy, the left's when unknown): annotate, the titles' tooltips.
    pub revs: (Option<String>, Option<String>),
    /// Annotated with Git Blame (S24).
    pub annotated: bool,
}

/// Where a diff of one of several files comes from (D-661): what opening
/// it asks.
#[derive(Clone, Debug, PartialEq)]
pub enum DiffSource {
    /// What a commit changed in the file.
    Commit {
        commit: String,
        parent: Option<String>,
        path: std::path::PathBuf,
    },
    /// The file at a revision (titled `title`) against the local one.
    Rev {
        rev: String,
        title: String,
        path: std::path::PathBuf,
    },
    /// The file at two commits.
    Versions {
        old: String,
        new: String,
        path: std::path::PathBuf,
    },
    /// The local file against `HEAD`.
    Local(std::path::PathBuf),
    /// A staging-area diff: staged (`HEAD` against the index) or not.
    Stage {
        path: std::path::PathBuf,
        staged: bool,
    },
}

impl DiffSource {
    pub fn path(&self) -> &std::path::Path {
        match self {
            DiffSource::Commit { path, .. }
            | DiffSource::Rev { path, .. }
            | DiffSource::Versions { path, .. }
            | DiffSource::Local(path)
            | DiffSource::Stage { path, .. } => path,
        }
    }
}

/// A stretch of the aligned layout (D-300): rows from `l` on the left and
/// from `r` on the right, `lr` and `rr` of them, starting at `v` along it.
/// A change is as long as its longer side; the shorter stops at its end.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seg {
    v: f32,
    l: f32,
    lr: f32,
    r: f32,
    rr: f32,
}

impl Seg {
    fn len(&self) -> f32 {
        self.lr.max(self.rr)
    }
}

/// Each pane's row (fractional) at position `v` along `segs`.
fn rows_at(segs: &[Seg], v: f32) -> (f32, f32) {
    let Some(last) = segs.last() else {
        return (v, v);
    };
    let seg = segs.iter().rev().find(|g| v >= g.v).unwrap_or(&segs[0]);
    let t = v - seg.v;
    if std::ptr::eq(seg, last) && t > seg.len() {
        // Past the end: both go on together.
        let over = t - seg.len();
        return (seg.l + seg.lr + over, seg.r + seg.rr + over);
    }
    let t = t.max(0.0);
    (seg.l + t.min(seg.lr), seg.r + t.min(seg.rr))
}

/// The position along `segs` showing row `row` of one pane (`left` or
/// the right): where that row is in its stretch.
fn v_of(segs: &[Seg], row: f32, left: bool) -> f32 {
    for g in segs {
        let (start, len) = if left { (g.l, g.lr) } else { (g.r, g.rr) };
        if len > 0.0 && row >= start && row < start + len {
            return g.v + (row - start);
        }
    }
    match segs.last() {
        Some(g) => {
            let (start, len) = if left { (g.l, g.lr) } else { (g.r, g.rr) };
            g.v + g.len() + (row - start - len).max(0.0)
        }
        None => row,
    }
}

/// A line of the unified view: from the old text (removed), the new one
/// (added), or both (unchanged); its line numbers on each side.
#[derive(Clone, Debug, PartialEq)]
struct UnifiedLine {
    old: Option<usize>,
    new: Option<usize>,
    /// The change it's part of, if any.
    change: Option<usize>,
}

/// `text` with whitespace as `ws` says it counts, line by line (the same
/// lines, so the diff's line numbers are the text's).
fn normalize(text: &str, ws: Whitespace) -> String {
    match ws {
        Whitespace::Exact => text.to_string(),
        Whitespace::Trim => text
            .split_inclusive('\n')
            .map(|l| {
                let nl = l.ends_with('\n');
                format!("{}{}", l.trim(), if nl { "\n" } else { "" })
            })
            .collect(),
        Whitespace::Ignore | Whitespace::IgnoreEmpty => text
            .chars()
            .filter(|c| *c == '\n' || !c.is_whitespace())
            .collect(),
    }
}

/// The changes between `old` and `new`, whitespace counted as `ws` says.
pub fn changes(old: &str, new: &str, ws: Whitespace) -> Vec<LineChange> {
    match ws {
        Whitespace::Exact => oxide_git::line_changes(old, new),
        // Empty lines added or removed aren't changes (S19).
        Whitespace::IgnoreEmpty => {
            let (o, n) = (normalize(old, ws), normalize(new, ws));
            let (ol, nl): (Vec<&str>, Vec<&str>) = (o.lines().collect(), n.lines().collect());
            let blank = |ls: &[&str], r: &Range<usize>| {
                ls.get(r.clone())
                    .is_none_or(|v| v.iter().all(|l| l.is_empty()))
            };
            oxide_git::line_changes(&o, &n)
                .into_iter()
                .filter(|c| !(blank(&ol, &c.old) && blank(&nl, &c.new)))
                .collect()
        }
        _ => oxide_git::line_changes(&normalize(old, ws), &normalize(new, ws)),
    }
}

/// The unchanged stretches between `changes` worth collapsing: each as
/// (old lines, new lines) to fold, `context()` lines kept next to each
/// change, at least two lines folded.
fn foldable(
    changes: &[LineChange],
    old_lines: usize,
    new_lines: usize,
) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out = Vec::new();
    let (mut o, mut n) = (0usize, 0usize);
    let mut push = |o0: usize, o1: usize, n0: usize, first: bool, last: bool| {
        let lead = if first { 0 } else { context() };
        let tail = if last { 0 } else { context() };
        if o1 >= o0 + lead + tail + 2 {
            let len = o1 - o0 - lead - tail;
            out.push((o0 + lead..o0 + lead + len, n0 + lead..n0 + lead + len));
        }
    };
    for (i, c) in changes.iter().enumerate() {
        push(o, c.old.start, n, i == 0, false);
        o = c.old.end;
        n = c.new.end;
    }
    push(o, old_lines, n, changes.is_empty(), true);
    let _ = new_lines;
    out
}

impl DiffTab {
    /// A diff of `old` (titled `old_title`) against `new`, a view the tab
    /// takes over (a shared view of the document, or a read-only one), of
    /// `path` (shown by both titles).
    pub fn new(
        tree: &mut WidgetTree,
        old: String,
        old_title: &str,
        mut new: EditorView,
        new_title: &str,
        path: &str,
        highlight: oxide_editor::Highlighter,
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
        // The toolbar: previous and next, the counter; the options at the
        // right.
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
        tree.add_child(
            bar,
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
        );
        let r = requests.clone();
        tree.add_child(
            bar,
            PopUpButton::new(
                vec!["Side-by-side viewer".into(), "Unified viewer".into()],
                0,
            )
            .flat()
            .chevron()
            .on_change(move |_, i| {
                r.borrow_mut().mode = Some(if i == 0 {
                    ViewMode::SideBySide
                } else {
                    ViewMode::Unified
                });
            }),
        );
        let r = requests.clone();
        tree.add_child(
            bar,
            PopUpButton::new(
                vec![
                    "Do not ignore".into(),
                    "Trim whitespaces".into(),
                    "Ignore whitespaces".into(),
                    "Ignore whitespaces and empty lines".into(),
                ],
                0,
            )
            .flat()
            .chevron()
            .on_change(move |_, i| {
                r.borrow_mut().whitespace = Some(match i {
                    0 => Whitespace::Exact,
                    1 => Whitespace::Trim,
                    2 => Whitespace::Ignore,
                    _ => Whitespace::IgnoreEmpty,
                });
            }),
        );
        let r = requests.clone();
        tree.add_child(
            bar,
            PopUpButton::new(
                vec![
                    "Highlight words".into(),
                    "Highlight characters".into(),
                    "Highlight lines".into(),
                    "Highlight split changes".into(),
                    "Do not highlight".into(),
                ],
                0,
            )
            .flat()
            .chevron()
            .on_change(move |_, i| {
                r.borrow_mut().granularity = Some(match i {
                    0 => Granularity::Words,
                    1 => Granularity::Chars,
                    2 => Granularity::Lines,
                    3 => Granularity::Split,
                    _ => Granularity::None,
                });
            }),
        );
        let r = requests.clone();
        tree.add_child(
            bar,
            Toggle::new("Collapse unchanged", true)
                .on_change(move |_, on| r.borrow_mut().collapse = Some(on)),
        );
        let r = requests.clone();
        let gear = tree.add_child(
            bar,
            IconBar::new(vec![(
                oxide_ui::icons::general_settings().clone(),
                "Settings".into(),
            )])
            .on_click(move |_, _| r.borrow_mut().gear = true),
        );
        // Each side's title.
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
        let half = || Style {
            flex_grow: 1.0,
            flex_basis: Dimension::length(0.0),
            ..Default::default()
        };
        let title = |t: &str| {
            if path.is_empty() {
                t.to_string()
            } else {
                format!("{t}  \u{b7}  {path}")
            }
        };
        let title_text = (title(old_title), title(new_title));
        let lt = tree.add_child(
            header,
            Label::new(title_text.0.clone())
                .color(theme::UI_TEXT_SECONDARY)
                .with_style(half())
                .elide(),
        );
        let rt = tree.add_child(
            header,
            Label::new(title_text.1.clone())
                .color(theme::UI_TEXT_SECONDARY)
                .with_style(half())
                .elide(),
        );
        let grow = Style {
            flex_direction: FlexDirection::Row,
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        };
        let body = tree.add_child(container, Panel::new(grow.clone()));
        let mut left_view = EditorView::new(&old, None, highlight);
        left_view.buffer.set_read_only(true);
        left_view.set_minimap(false);
        new.set_minimap(false);
        // One scroll for both panes (D-300): their wheel and trackpad
        // scrolling goes to the tab, which moves both. The left's numbers
        // are drawn by the divider, against the right's, and only the right
        // has a scrollbar. Changed lines are tinted through the gutter.
        let sink: Rc<std::cell::Cell<f32>> = Rc::default();
        left_view.set_gutter(false);
        left_view.set_track(false);
        left_view.set_scroll_sink(Some(sink.clone()));
        new.set_scroll_sink(Some(sink.clone()));
        new.set_line_backgrounds_in_gutter(true);
        let editable = !new.buffer.read_only();
        let left = tree.add_child(body, left_view);
        let r = requests.clone();
        let divider = tree.add_child(
            body,
            Divider::new(editable.then(|| Arrows {
                side: ArrowSide::Left,
                tip: "Revert this change",
                ignore: false,
                on_click: Rc::new(move |k, _| r.borrow_mut().revert.push(k)),
            })),
        );
        let right = tree.add_child(body, new);
        // The unified view, hidden until asked for.
        let mut uni = EditorView::new("", None, Box::new(|_| Vec::new()));
        uni.buffer.set_read_only(true);
        uni.set_minimap(false);
        let unified_host = tree.add_child(container, Panel::new(grow));
        let unified = tree.add_child(unified_host, uni);
        tree.set_hidden(unified_host, true);
        Self {
            container,
            left,
            right,
            divider,
            body,
            unified,
            counter,
            titles: (lt, rt),
            title_text,
            old,
            version: None,
            scrolls: (f32::NAN, f32::NAN),
            shown: None,
            changes: Vec::new(),
            mode: ViewMode::SideBySide,
            whitespace: Whitespace::Exact,
            granularity: Granularity::Words,
            collapse: true,
            requests,
            collapsed: Vec::new(),
            fold_gens: (0, 0),
            fold_pending: true,
            opened: false,
            unified_lines: Vec::new(),
            unified_for: None,
            parser: None,
            parsing: Vec::new(),
            counter_text: String::new(),
            sink,
            v: f32::NAN,
            segs: Vec::new(),
            segs_for: None,
            partial: None,
            keyed: Rc::default(),
            partial_seen: None,
            unified_checks_seen: None,
            file: None,
            stage: None,
            stage_ask: Rc::default(),
            stage_arrows: false,
            index_version: None,
            index_unsaved: false,
            index_seen: String::new(),
            chain: None,
            past_end: None,
            bar,
            review: None,
            gear,
            gear_asked: false,
            options: DiffOptions::default(),
            revs: (None, None),
            annotated: false,
        }
    }

    /// The diff's settings (S24): one scroll or each pane its own, soft
    /// wraps, line numbers (the left's, drawn by the divider; the right's
    /// come with the panes' visuals).
    pub fn set_options(&mut self, tree: &mut WidgetTree, o: DiffOptions) {
        if o == self.options {
            return;
        }
        let was = self.options;
        self.options = o;
        if o.sync_scroll != was.sync_scroll {
            let sink = o.sync_scroll.then(|| self.sink.clone());
            for (pane, left) in [(self.left, true), (self.right, false)] {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(pane) {
                    e.set_scroll_sink(sink.clone());
                    // Each its own scroll: the left gets its scrollbar.
                    if left {
                        e.set_track(!o.sync_scroll);
                    }
                }
            }
            self.v = f32::NAN;
        }
        if o.soft_wrap != was.soft_wrap {
            for pane in [self.left, self.right, self.unified] {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(pane) {
                    e.set_soft_wrap(o.soft_wrap);
                }
            }
            self.segs_for = None;
        }
        // The divider's numbers and bands again.
        self.shown = None;
        let f = tree.frame(self.container);
        tree.invalidate(f);
        tree.set_needs_layout();
    }

    pub fn options(&self) -> DiffOptions {
        self.options
    }

    /// The gear's menu asked for (S24): where the gear is.
    pub fn take_gear(&mut self, tree: &WidgetTree) -> Option<Rect> {
        std::mem::take(&mut self.gear_asked).then(|| tree.frame(self.gear))
    }

    /// The gear's frame (the settings popup opened by its action).
    pub fn gear_frame(&self, tree: &WidgetTree) -> Rect {
        tree.frame(self.gear)
    }

    /// Focus the other pane (S24, IntelliJ's Focus Opposite Pane, ⌃⇧Tab):
    /// whether the diff had focus and showed two panes.
    pub fn focus_opposite(&self, tree: &mut WidgetTree) -> bool {
        if self.mode != ViewMode::SideBySide {
            return false;
        }
        let other = match tree.focused() {
            Some(f) if f == self.left => self.right,
            Some(f) if f == self.right => self.left,
            _ => return false,
        };
        tree.set_focus(Some(other));
        true
    }

    /// Each side's commit described (S24), shown when the mouse rests on
    /// its title.
    pub fn set_title_tips(
        &self,
        tree: &mut WidgetTree,
        left: Option<String>,
        right: Option<String>,
    ) {
        for (id, tip) in [(self.titles.0, left), (self.titles.1, right)] {
            if let Some(l) = tree.get_mut_quiet::<Label>(id) {
                l.set_tooltip(tip);
            }
        }
    }

    /// The titles' tooltips (tests).
    #[cfg(test)]
    pub fn title_tips_for_tests(&self, tree: &mut WidgetTree) -> (Option<String>, Option<String>) {
        let tip = |tree: &mut WidgetTree, id| {
            tree.get_mut_quiet::<Label>(id)
                .and_then(|l| l.tooltip_text().map(str::to_string))
        };
        (tip(tree, self.titles.0), tip(tree, self.titles.1))
    }

    /// The left pane's gutter (S24): shown while it's annotated (its
    /// numbers stay the divider's).
    pub fn set_left_gutter(&self, tree: &mut WidgetTree, on: bool) {
        if let Some(e) = tree.get_mut_quiet::<EditorView>(self.left) {
            e.set_gutter(on);
        }
        tree.set_needs_layout();
    }

    /// Make it a staging-area diff (D-655): each change's « stages it
    /// (`staged` false: the index against the file) or unstages it (true:
    /// HEAD against the index).
    pub fn set_stage(&mut self, tree: &mut WidgetTree, staged: bool) {
        self.stage = Some(staged);
        // The index's side editable, as IntelliJ's index document (D-657).
        let pane = self.index_pane().unwrap_or(self.right);
        if let Some(e) = tree.get_mut_quiet::<EditorView>(pane) {
            e.buffer.set_read_only(false);
            // Save All reaches the workbench, which saves it into the index.
            e.set_owner_saves(true);
            self.index_version = Some(e.buffer.version());
        }
    }

    /// The pane showing the index: the right of a staged diff, the left of
    /// an unstaged one.
    fn index_pane(&self) -> Option<WidgetId> {
        Some(if self.stage? { self.right } else { self.left })
    }

    /// The index as shown (with what's typed there).
    pub fn index_text(&self, tree: &mut WidgetTree) -> Option<String> {
        let pane = self.index_pane()?;
        tree.get_mut_quiet::<EditorView>(pane)
            .map(|e| e.buffer.text())
    }

    /// The other side's text: `HEAD`'s (staged) or the file's (unstaged).
    pub fn other_text(&self, tree: &mut WidgetTree) -> Option<String> {
        if self.stage? {
            Some(self.old.clone())
        } else {
            tree.get_mut_quiet::<EditorView>(self.right)
                .map(|e| e.buffer.text())
        }
    }

    /// The index pane's text, unsaved: taken to be put in the index.
    pub fn take_unsaved(&mut self) -> Option<String> {
        std::mem::take(&mut self.index_unsaved).then(|| self.index_seen.clone())
    }

    /// The index's new text (an arrow's, a line action's) shown at once.
    pub fn set_index_text(&mut self, tree: &mut WidgetTree, text: &str) {
        let Some(pane) = self.index_pane() else {
            return;
        };
        if let Some(e) = tree.get_mut::<EditorView>(pane)
            && e.buffer.text() != text
        {
            let all = 0..e.buffer.len_chars();
            e.buffer.apply_edits(vec![(all, text.to_string())], 0);
        }
        self.index_version = tree
            .get_mut_quiet::<EditorView>(pane)
            .map(|e| e.buffer.version());
        self.index_unsaved = false;
        self.parse(tree, pane);
        if pane == self.left {
            self.old = text.to_string();
        }
        self.version = None;
        self.unified_for = None;
        let f = tree.frame(pane);
        tree.invalidate(f);
    }

    /// Typed in the index's pane: unsaved; on the left, the new old side.
    fn track_index_edits(&mut self, tree: &mut WidgetTree) {
        let Some(pane) = self.index_pane() else {
            return;
        };
        let Some((version, text)) = tree
            .get_mut_quiet::<EditorView>(pane)
            .map(|e| (e.buffer.version(), e.buffer.text()))
        else {
            return;
        };
        if Some(version) == self.index_version {
            return;
        }
        self.index_version = Some(version);
        self.index_unsaved = true;
        self.index_seen = text.clone();
        self.parse(tree, pane);
        if pane == self.left && text != self.old {
            self.old = text;
            self.version = None;
            self.unified_for = None;
        }
    }

    /// Whether it's a staging-area diff, and which.
    pub fn stage(&self) -> Option<bool> {
        self.stage
    }

    /// The change an arrow asked for: whether it's staged (unstage it),
    /// and its lines on the right (the index's, or the file's).
    pub fn take_stage_ask(&mut self) -> Option<(bool, Range<usize>)> {
        let k = self.stage_ask.borrow_mut().take()?;
        let c = self.changes.get(k)?;
        Some((self.stage?, c.new.clone()))
    }

    /// New texts (D-655: the index changed): the left, and a read-only
    /// right's.
    pub fn set_texts(&mut self, tree: &mut WidgetTree, old: String, new: Option<String>) {
        // What's typed in the index's pane and not saved stays (D-657).
        let index_pane = self.index_pane();
        let keep = |pane| self.index_unsaved && index_pane == Some(pane);
        if let Some(new) = new
            && !keep(self.right)
            && let Some(e) = tree.get_mut::<EditorView>(self.right)
            && (e.buffer.read_only() || index_pane == Some(self.right))
            && e.buffer.text() != new
        {
            let ro = e.buffer.read_only();
            e.buffer.set_read_only(false);
            let all = 0..e.buffer.len_chars();
            e.buffer.apply_edits(vec![(all, new)], 0);
            e.buffer.set_read_only(ro);
        }
        if old != self.old && !keep(self.left) {
            if let Some(e) = tree.get_mut::<EditorView>(self.left) {
                let ro = e.buffer.read_only();
                e.buffer.set_read_only(false);
                let all = 0..e.buffer.len_chars();
                e.buffer.apply_edits(vec![(all, old.clone())], 0);
                e.buffer.set_read_only(ro);
            }
            self.old = old;
        }
        if let Some(pane) = index_pane {
            self.index_version = tree
                .get_mut_quiet::<EditorView>(pane)
                .map(|e| e.buffer.version());
        }
        // Their colours for the new texts.
        for pane in [self.left, self.right] {
            if tree
                .get_mut_quiet::<EditorView>(pane)
                .is_some_and(|e| e.buffer.read_only() || index_pane == Some(pane))
            {
                self.parse(tree, pane);
            }
        }
        self.version = None;
        self.unified_for = None;
        // The unchanged stretches folded again, both sides repainted.
        self.fold_pending = true;
        for pane in [self.left, self.right] {
            let f = tree.frame(pane);
            tree.invalidate(f);
        }
    }

    /// Make it a commit diff (D-653): a checkbox for each change and its
    /// lines, ticking what's committed (`None`: an ordinary diff).
    pub fn set_partial(&mut self, partial: Option<PartialChecks>) {
        self.partial = partial;
        self.partial_seen = None;
        self.version = None;
    }

    /// The diff's commit selection, if it's a commit diff.
    pub fn partial(&self) -> Option<&PartialChecks> {
        self.partial.as_ref()
    }

    /// Each change's checkbox as drawn (tests).
    #[cfg(test)]
    pub fn checks_for_tests(&self, tree: &mut WidgetTree) -> Vec<crate::partial::Tick> {
        tree.get_mut_quiet::<Divider>(self.divider)
            .and_then(|d| d.checks.as_ref())
            .map(|c| c.ticks.iter().map(|t| t.0).collect())
            .unwrap_or_default()
    }

    /// A change's arrow clicked (tests).
    #[cfg(test)]
    pub fn click_arrow_for_tests(&self, tree: &mut WidgetTree, k: usize) {
        let f = tree
            .get_mut_quiet::<Divider>(self.divider)
            .and_then(|d| d.arrows_on.as_ref())
            .map(|a| a.on_click.clone());
        if let Some(f) = f {
            f(k, false);
        }
    }

    /// A checkbox clicked (tests): change `k`, or one of its lines.
    #[cfg(test)]
    pub fn click_check_for_tests(
        &self,
        tree: &mut WidgetTree,
        k: usize,
        line: Option<(bool, usize)>,
    ) {
        let f = tree
            .get_mut_quiet::<Divider>(self.divider)
            .and_then(|d| d.checks.as_ref())
            .map(|c| c.on_click.clone());
        if let Some(f) = f {
            f(k, line);
        }
    }

    /// Include or Exclude Lines into Commit (D-653): the changed lines the
    /// right side's selection covers (or the caret's line), and the
    /// removals at those places, put in or out. Whether there were any.
    pub fn include_lines(&mut self, tree: &mut WidgetTree, on: bool) -> bool {
        let Some(p) = self.partial.clone() else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(self.right) else {
            return false;
        };
        let sel = e.buffer.sel.range();
        let first = e.buffer.char_to_line_col(sel.start).0;
        let last = e.buffer.char_to_line_col(sel.end).0.max(first);
        let mut any = false;
        {
            let mut s = p.selection.borrow_mut();
            for (k, c) in self.keyed.borrow().iter() {
                // The change's rows on the right: its new lines, or the
                // line it was removed before.
                let rows = c.new.start..c.new.end.max(c.new.start + 1);
                if rows.end <= first || rows.start > last {
                    continue;
                }
                for i in 0..c.new.len() {
                    let line = c.new.start + i;
                    if line >= first && line <= last {
                        s.set_line(*k, c, true, i, on);
                        any = true;
                    }
                }
                for i in 0..c.old.len() {
                    s.set_line(*k, c, false, i, on);
                    any = true;
                }
            }
        }
        if any {
            p.version.set(p.version.get() + 1);
        }
        any
    }

    /// Whether this is a commit diff with its right side focused.
    pub fn commit_diff_focused(&self, tree: &WidgetTree) -> bool {
        self.partial.is_some() && tree.focused() == Some(self.right)
    }

    /// How much of the file its checkboxes tick (as last diffed).
    pub fn partial_tick(&self) -> Option<crate::partial::Tick> {
        let p = self.partial.as_ref()?;
        let keyed = self.keyed.borrow();
        if keyed.is_empty() {
            return None;
        }
        Some(crate::partial::file_tick(&keyed, &p.selection.borrow()))
    }

    /// The checkboxes as the selection has them, and what a click does.
    fn sync_checks(&mut self, tree: &mut WidgetTree, new: Option<&str>) {
        let exact = self.whitespace == Whitespace::Exact;
        let Some(p) = self.partial.clone().filter(|_| exact) else {
            // Compared loosely, the changes aren't the commit's: none.
            if tree
                .get_mut_quiet::<Divider>(self.divider)
                .is_some_and(|d| d.checks.is_some())
            {
                if let Some(d) = tree.get_mut::<Divider>(self.divider) {
                    d.checks = None;
                }
                tree.set_needs_layout();
            }
            return;
        };
        if let Some(new) = new {
            let keyed = crate::partial::keyed(&self.old, new);
            let keys: std::collections::HashSet<u64> = keyed.iter().map(|(k, _)| *k).collect();
            let before = p.selection.borrow().clone();
            p.selection.borrow_mut().retain_keys(&keys);
            if *p.selection.borrow() != before {
                p.version.set(p.version.get() + 1);
            }
            *self.keyed.borrow_mut() = keyed;
        } else if self.partial_seen == Some(p.version.get()) {
            return;
        }
        self.partial_seen = Some(p.version.get());
        let sel = p.selection.borrow();
        let ticks = self
            .keyed
            .borrow()
            .iter()
            .map(|(k, c)| {
                (
                    sel.tick(*k, c),
                    (0..c.old.len())
                        .map(|j| sel.line_in(*k, false, j))
                        .collect(),
                    (0..c.new.len()).map(|j| sel.line_in(*k, true, j)).collect(),
                )
            })
            .collect();
        drop(sel);
        let (keyed, p2) = (self.keyed.clone(), p.clone());
        let on_click: OnCheck = Rc::new(move |i, line| {
            let Some((k, c)) = keyed.borrow().get(i).cloned() else {
                return;
            };
            let mut sel = p2.selection.borrow_mut();
            match line {
                None => sel.toggle_change(k, &c),
                Some((new, j)) => sel.toggle_line(k, &c, new, j),
            }
            p2.version.set(p2.version.get() + 1);
        });
        let relayout = tree
            .get_mut_quiet::<Divider>(self.divider)
            .is_some_and(|d| d.checks.is_none());
        if let Some(d) = tree.get_mut::<Divider>(self.divider) {
            d.checks = Some(Checks { ticks, on_click });
        }
        if relayout {
            tree.set_needs_layout();
        }
        let f = tree.frame(self.divider);
        tree.invalidate(f);
    }

    pub fn left(&self) -> WidgetId {
        self.left
    }

    /// Both panes (for the editor settings, D-160).
    pub fn panes(&self) -> [WidgetId; 2] {
        [self.left, self.right]
    }

    /// How the tab parses texts for their colours (D-299).
    pub fn set_parser(&mut self, parser: Parser) {
        self.parser = Some(parser);
    }

    /// Colour `pane` from a parse of its text, on a worker; adopted when
    /// it's done (in `sync`).
    pub fn parse(&mut self, tree: &mut WidgetTree, pane: WidgetId) {
        let Some(parser) = &self.parser else { return };
        let Some(rope) = tree
            .get_mut_quiet::<EditorView>(pane)
            .map(|e| e.buffer.rope().clone())
        else {
            return;
        };
        self.parsing.retain(|(p, _)| *p != pane);
        if let Some(rx) = parser(rope) {
            self.parsing.push((pane, rx));
        }
    }

    /// Parses that are done: their panes coloured.
    fn adopt_parses(&mut self, tree: &mut WidgetTree) {
        let mut done = Vec::new();
        self.parsing.retain(|(pane, rx)| match rx.try_recv() {
            Ok(doc) => {
                done.push((*pane, doc));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (pane, doc) in done {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(pane) {
                e.set_line_styles(crate::syntax::static_styles(doc));
                let f = tree.frame(pane);
                tree.invalidate(f);
            }
        }
    }

    /// Next (F7) or previous (⇧F7) difference, as if from the toolbar.
    pub fn go(&mut self, forward: bool) {
        let mut r = self.requests.borrow_mut();
        if forward {
            r.next = true;
        } else {
            r.prev = true;
        }
    }

    /// Each frame: apply what was asked, re-diff after the right side or the
    /// options change, keep the sides level as either scrolls, and repaint
    /// the divider when they move.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        if !self.parsing.is_empty() {
            self.adopt_parses(tree);
        }
        let asked = std::mem::take(&mut *self.requests.borrow_mut());
        self.gear_asked |= asked.gear;
        // A staging-area diff's « on each change (D-655).
        if let Some(staged) = self.stage
            && !self.stage_arrows
        {
            self.stage_arrows = true;
            let ask = self.stage_ask.clone();
            if let Some(d) = tree.get_mut::<Divider>(self.divider) {
                d.arrows_on = Some(Arrows {
                    side: ArrowSide::Right,
                    tip: if staged { "Unstage" } else { "Stage" },
                    ignore: false,
                    on_click: Rc::new(move |k, _| *ask.borrow_mut() = Some(k)),
                });
            }
        }
        let mut rediff = false;
        if let Some(ws) = asked.whitespace
            && ws != self.whitespace
        {
            self.whitespace = ws;
            rediff = true;
            self.fold_pending = true;
        }
        if let Some(g) = asked.granularity
            && g != self.granularity
        {
            self.granularity = g;
            rediff = true;
        }
        if let Some(on) = asked.collapse
            && on != self.collapse
        {
            self.collapse = on;
            self.fold_pending = true;
        }
        if let Some(m) = asked.mode
            && m != self.mode
        {
            self.mode = m;
            let unified = m == ViewMode::Unified;
            tree.set_hidden(self.body, unified);
            if let Some(host) = tree.parent(self.unified) {
                tree.set_hidden(host, !unified);
            }
            tree.set_hidden(self.titles.1, unified);
            let t = if unified {
                format!("{}  \u{2192}  {}", self.title_text.0, self.title_text.1)
            } else {
                self.title_text.0.clone()
            };
            if let Some(l) = tree.get_mut::<Label>(self.titles.0) {
                l.set_text(t);
            }
            tree.set_needs_layout();
            self.unified_for = None;
        }
        for k in asked.revert {
            self.revert(tree, k);
        }
        self.track_index_edits(tree);
        let Some(r) = tree.get_mut_quiet::<EditorView>(self.right) else {
            return;
        };
        let mut rects = r.sync_shared();
        // Only when the text, the rows shown or the colours moved (D-299):
        // querying the syntax layer each frame cost 3 ms on a big file.
        rects.extend(r.restyle_if_changed());
        let version = r.buffer.version();
        let changed = self.version != Some(version) || rediff;
        let new = if changed || self.mode == ViewMode::Unified {
            Some(r.buffer.text())
        } else {
            None
        };
        if changed {
            self.version = Some(version);
            let new = new.as_deref().unwrap_or_default();
            self.changes = changes(&self.old, new, self.whitespace);
            let (old_bg, new_bg) = backgrounds(
                &self.old,
                new,
                &self.changes,
                self.granularity,
                self.whitespace,
            );
            let r = tree.get_mut_quiet::<EditorView>(self.right).unwrap();
            if r.set_backgrounds(new_bg.0, new_bg.1) {
                rects.push(tree.frame(self.right));
            }
            if let Some(l) = tree.get_mut_quiet::<EditorView>(self.left)
                && l.set_backgrounds(old_bg.0, old_bg.1)
            {
                rects.push(tree.frame(self.left));
            }
            // The scrollbars' marks.
            let marks = |old_side: bool| -> Vec<(Range<usize>, Paint)> {
                self.changes
                    .iter()
                    .map(|c| {
                        let r = if old_side {
                            c.old.clone()
                        } else {
                            c.new.clone()
                        };
                        (r.start..r.end.max(r.start + 1), stripe(c.kind).into())
                    })
                    .collect()
            };
            let (lm, rm) = (marks(true), marks(false));
            for (pane, m) in [(self.left, lm), (self.right, rm)] {
                if let Some(rect) = tree
                    .get_mut_quiet::<EditorView>(pane)
                    .and_then(|e| e.set_stripe_marks(m))
                {
                    rects.push(rect);
                }
            }
        }
        // A commit diff's checkboxes (D-653).
        if self.partial.is_some() || changed {
            let text = if changed { new.as_deref() } else { None };
            self.sync_checks(tree, text);
        }
        if self.fold_pending && self.version.is_some() {
            self.fold_pending = false;
            self.refold(tree);
            rects.push(tree.frame(self.left));
            rects.push(tree.frame(self.right));
        }
        self.mirror_folds(tree);
        if self.mode == ViewMode::Unified {
            let key = (version, self.whitespace, self.granularity);
            let rebuilt = self.unified_for != Some(key);
            if rebuilt {
                self.unified_for = Some(key);
                let new = new.unwrap_or_default();
                self.build_unified(tree, &new);
                rects.push(tree.frame(self.unified));
            }
            // A commit diff's checkboxes in its gutter (D-653).
            rects.extend(self.sync_unified_checks(tree, rebuilt));
        }
        for rect in rects {
            tree.invalidate(rect);
        }
        // Navigation: asked, or the first change once there's a diff.
        if !self.opened && !self.changes.is_empty() {
            self.opened = true;
            self.navigate(tree, Some(0));
        } else if asked.next || asked.prev {
            let target = self.step(tree, asked.next);
            if target.is_some() {
                self.navigate(tree, target);
            } else if self.chain.is_some() {
                // Past the last (first) change: the next (previous) file.
                self.past_end = Some(asked.next);
            }
        }
        self.update_counter(tree);
        if self.mode == ViewMode::SideBySide {
            self.sync_scrolls(tree, changed);
        }
    }

    /// The unified view's checkboxes (D-653): on each changed row a box for
    /// the line, and on a change's first row one for the change before it
    /// (room kept on the others); clicks on them toggle as the divider's
    /// do. Returns the rows to repaint.
    fn sync_unified_checks(&mut self, tree: &mut WidgetTree, rebuilt: bool) -> Vec<Rect> {
        use crate::partial::Tick;
        let clicks = tree
            .get_mut_quiet::<EditorView>(self.unified)
            .map(|e| e.take_marker_clicks())
            .unwrap_or_default();
        let on = self.partial.is_some() && self.whitespace == Whitespace::Exact;
        if on {
            for (row, i) in clicks {
                let Some(l) = self.unified_lines.get(row) else {
                    continue;
                };
                let Some(k) = l.change else {
                    continue;
                };
                let first =
                    self.unified_lines.iter().position(|x| x.change == Some(k)) == Some(row);
                let Some(c) = self.keyed.borrow().get(k).map(|(_, c)| c.clone()) else {
                    continue;
                };
                let line = match (l.old, l.new) {
                    (_, Some(n)) if c.new.contains(&n) => (true, n - c.new.start),
                    (Some(o), _) => (false, o - c.old.start),
                    _ => continue,
                };
                let what = if i == 0 && first { None } else { Some(line) };
                if i == 0 && !first {
                    continue; // the room kept, not a box
                }
                self.click_check(k, what);
            }
        }
        let p = self.partial.clone().filter(|_| on);
        let seen = p.as_ref().map(|p| p.version.get());
        if !rebuilt && seen == self.unified_checks_seen {
            return Vec::new();
        }
        self.unified_checks_seen = seen;
        let mut markers = Vec::new();
        if let Some(p) = &p {
            let sel = p.selection.borrow();
            let keyed = self.keyed.borrow();
            let icon = |t: Tick| {
                match t {
                    Tick::All => oxide_ui::icons::gutter_checkbox_on(),
                    Tick::Some => oxide_ui::icons::gutter_checkbox_partial(),
                    Tick::None => oxide_ui::icons::gutter_checkbox_off(),
                }
                .clone()
            };
            for (row, l) in self.unified_lines.iter().enumerate() {
                let Some(k) = l.change else {
                    continue;
                };
                let Some((key, c)) = keyed.get(k) else {
                    continue;
                };
                let first = row == 0 || self.unified_lines[row - 1].change != Some(k);
                markers.push((
                    row,
                    if first {
                        icon(sel.tick(*key, c))
                    } else {
                        oxide_ui::icons::gutter_blank().clone()
                    },
                ));
                let inn = match (l.old, l.new) {
                    (_, Some(n)) if c.new.contains(&n) => sel.line_in(*key, true, n - c.new.start),
                    (Some(o), _) if c.old.contains(&o) => sel.line_in(*key, false, o - c.old.start),
                    _ => true,
                };
                markers.push((row, icon(if inn { Tick::All } else { Tick::None })));
            }
        }
        tree.get_mut_quiet::<EditorView>(self.unified)
            .map(|e| e.set_gutter_markers(markers))
            .unwrap_or_default()
    }

    /// A checkbox clicked (the divider's or the unified gutter's).
    fn click_check(&self, k: usize, line: CheckLine) {
        let Some(p) = &self.partial else {
            return;
        };
        let Some((key, c)) = self.keyed.borrow().get(k).cloned() else {
            return;
        };
        let mut sel = p.selection.borrow_mut();
        match line {
            None => sel.toggle_change(key, &c),
            Some((new, j)) => sel.toggle_line(key, &c, new, j),
        }
        p.version.set(p.version.get() + 1);
    }

    /// The change the caret is in (or at, for a removal), and the caret's
    /// line, in the view on screen.
    fn caret_change(&self, tree: &mut WidgetTree) -> (Option<usize>, usize) {
        if self.mode == ViewMode::Unified {
            let line = tree
                .get_mut_quiet::<EditorView>(self.unified)
                .map_or(0, |e| e.buffer.char_to_line_col(e.buffer.caret()).0);
            let k = self.unified_lines.get(line).and_then(|l| l.change);
            return (k, line);
        }
        let line = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(0, |e| e.buffer.char_to_line_col(e.buffer.caret()).0);
        let k = self
            .changes
            .iter()
            .position(|c| c.new.contains(&line) || (c.new.is_empty() && c.new.start == line));
        (k, line)
    }

    /// Where a change starts in the view on screen (its line).
    fn start_line(&self, k: usize) -> usize {
        match self.mode {
            ViewMode::SideBySide => self.changes[k].new.start,
            ViewMode::Unified => self
                .unified_lines
                .iter()
                .position(|l| l.change == Some(k))
                .unwrap_or(0),
        }
    }

    /// The next or previous change from the caret, if there is one.
    fn step(&self, tree: &mut WidgetTree, forward: bool) -> Option<usize> {
        let n = self.changes.len();
        let (at, line) = self.caret_change(tree);
        match (at, forward) {
            (Some(k), true) => (k + 1 < n).then_some(k + 1),
            (Some(k), false) => k.checked_sub(1),
            (None, true) => (0..n).find(|&k| self.start_line(k) > line),
            (None, false) => (0..n).rev().find(|&k| self.start_line(k) < line),
        }
    }

    /// The caret to change `k`'s start, its lines shown a third of the way
    /// down (any fold over them opened).
    fn navigate(&mut self, tree: &mut WidgetTree, k: Option<usize>) {
        let Some(k) = k else { return };
        let line = self.start_line(k);
        let pane = match self.mode {
            ViewMode::SideBySide => self.right,
            ViewMode::Unified => self.unified,
        };
        if let Some(e) = tree.get_mut::<EditorView>(pane) {
            e.go_to(line as u32, 0);
        }
    }

    /// "2 of 4 differences", "4 differences", "No differences".
    fn update_counter(&mut self, tree: &mut WidgetTree) {
        let n = self.changes.len();
        let (at, _) = self.caret_change(tree);
        let text = match (n, at) {
            (0, _) => "No differences".to_string(),
            (_, Some(k)) => format!(
                "{} of {n} difference{}",
                k + 1,
                if n == 1 { "" } else { "s" }
            ),
            (1, None) => "1 difference".to_string(),
            (_, None) => format!("{n} differences"),
        };
        if text != self.counter_text {
            self.counter_text = text.clone();
            if let Some(l) = tree.get_mut::<Label>(self.counter) {
                l.set_text(text);
            }
            tree.set_needs_layout();
        }
    }

    /// Put change `k` back on the right as it was on the left (one undo
    /// step).
    fn revert(&mut self, tree: &mut WidgetTree, k: usize) {
        let Some(c) = self.changes.get(k).cloned() else {
            return;
        };
        let old_lines: Vec<&str> = self.old.split_inclusive('\n').collect();
        // The old lines exactly, their newlines with them: at the
        // document's end that's the old text's own ending.
        let text: String = old_lines
            .get(c.old.clone())
            .map(|l| l.concat())
            .unwrap_or_default();
        let Some(e) = tree.get_mut::<EditorView>(self.right) else {
            return;
        };
        if e.buffer.read_only() {
            return;
        }
        let lines = e.buffer.line_count();
        let char_at = |line: usize| {
            if line >= lines {
                e.buffer.len_chars()
            } else {
                e.buffer.line_col_to_char(line, 0)
            }
        };
        let (start, end) = (char_at(c.new.start), char_at(c.new.end));
        let caret = start + text.chars().count();
        e.buffer
            .apply_edits(vec![(start..end, text)], caret.min(start));
        let f = tree.frame(self.right);
        tree.invalidate(f);
    }

    /// Fold the unchanged stretches in both panes (or open them all).
    fn refold(&mut self, tree: &mut WidgetTree) {
        let old_lines = self.old.split_inclusive('\n').count().max(1);
        let new_lines = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(0, |e| e.buffer.line_count());
        self.collapsed = if self.collapse {
            foldable(&self.changes, old_lines, new_lines)
        } else {
            Vec::new()
        };
        for (pane, old_side) in [(self.left, true), (self.right, false)] {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(pane) {
                e.expand_all();
                for (o, n) in &self.collapsed {
                    let r = if old_side { o } else { n };
                    let label = format!("{} unchanged lines", r.len());
                    e.collapse_labeled(r.start, r.end - 1, label);
                }
            }
        }
        self.fold_gens = self.gens(tree);
        self.shown = None;
    }

    fn gens(&self, tree: &mut WidgetTree) -> (u64, u64) {
        let g = |tree: &mut WidgetTree, w| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0, |e| e.fold_generation())
        };
        (g(tree, self.left), g(tree, self.right))
    }

    /// A stretch opened in one pane opens in the other.
    fn mirror_folds(&mut self, tree: &mut WidgetTree) {
        if self.collapsed.is_empty() || self.gens(tree) == self.fold_gens {
            return;
        }
        let firsts = |tree: &mut WidgetTree, w| -> Vec<usize> {
            tree.get_mut_quiet::<EditorView>(w)
                .map(|e| e.collapsed_lines().into_iter().map(|f| f.0).collect())
                .unwrap_or_default()
        };
        let (lf, rf) = (firsts(tree, self.left), firsts(tree, self.right));
        let mut keep = Vec::new();
        for (o, n) in std::mem::take(&mut self.collapsed) {
            let (l, r) = (lf.contains(&o.start), rf.contains(&n.start));
            if l && r {
                keep.push((o, n));
                continue;
            }
            if l && let Some(e) = tree.get_mut::<EditorView>(self.left) {
                e.expand(o.start);
            }
            if r && let Some(e) = tree.get_mut::<EditorView>(self.right) {
                e.expand(n.start);
            }
        }
        self.collapsed = keep;
        self.fold_gens = self.gens(tree);
        self.shown = None;
        for w in [self.left, self.right] {
            let f = tree.frame(w);
            tree.invalidate(f);
        }
    }

    /// The unified view's text, numbers and tints from the diff.
    fn build_unified(&mut self, tree: &mut WidgetTree, new: &str) {
        let olines: Vec<&str> = self.old.split_inclusive('\n').collect();
        let nlines: Vec<&str> = new.split_inclusive('\n').collect();
        let mut text = String::new();
        let mut lines: Vec<UnifiedLine> = Vec::new();
        let mut line_bg: Vec<(Range<usize>, Paint)> = Vec::new();
        let mut word_bg: Vec<(Range<usize>, Paint)> = Vec::new();
        let mut chars = 0usize;
        let push = |text: &mut String, chars: &mut usize, l: &str| {
            let l = if l.ends_with('\n') {
                l.to_string()
            } else {
                format!("{l}\n")
            };
            *chars += l.chars().count();
            text.push_str(&l);
        };
        let (mut o, mut n) = (0usize, 0usize);
        for (k, c) in self.changes.iter().enumerate() {
            while n < c.new.start {
                push(&mut text, &mut chars, nlines.get(n).copied().unwrap_or(""));
                lines.push(UnifiedLine {
                    old: Some(o),
                    new: Some(n),
                    change: None,
                });
                o += 1;
                n += 1;
            }
            let a = olines
                .get(c.old.clone())
                .map(|l| l.concat())
                .unwrap_or_default();
            let b = nlines
                .get(c.new.clone())
                .map(|l| l.concat())
                .unwrap_or_default();
            let (wa, wb) = inner_changes(&a, &b, c.kind, self.granularity, self.whitespace);
            let removed_at = lines.len();
            let removed_chars = chars;
            for i in c.old.clone() {
                push(&mut text, &mut chars, olines.get(i).copied().unwrap_or(""));
                lines.push(UnifiedLine {
                    old: Some(i),
                    new: None,
                    change: Some(k),
                });
            }
            if !c.old.is_empty() {
                line_bg.push((removed_at..lines.len(), DELETED.into()));
                word_bg.extend(
                    wa.into_iter()
                        .map(|r| (to_chars(&a, removed_chars, r), REMOVED_WORD.into())),
                );
            }
            let added_at = lines.len();
            let added_chars = chars;
            for i in c.new.clone() {
                push(&mut text, &mut chars, nlines.get(i).copied().unwrap_or(""));
                lines.push(UnifiedLine {
                    old: None,
                    new: Some(i),
                    change: Some(k),
                });
            }
            if !c.new.is_empty() {
                line_bg.push((added_at..lines.len(), ADDED.into()));
                word_bg.extend(
                    wb.into_iter()
                        .map(|r| (to_chars(&b, added_chars, r), ADDED_WORD.into())),
                );
            }
            o = c.old.end;
            n = c.new.end;
        }
        while n < nlines.len() {
            push(&mut text, &mut chars, nlines[n]);
            lines.push(UnifiedLine {
                old: Some(o),
                new: Some(n),
                change: None,
            });
            o += 1;
            n += 1;
        }
        if text.ends_with('\n') {
            text.pop();
        }
        let width = |v: usize| v.to_string().len();
        let wo = width(olines.len().max(1));
        let wn = width(nlines.len().max(1));
        let labels: Vec<String> = lines
            .iter()
            .map(|l| {
                let f = |v: Option<usize>, w: usize| {
                    v.map_or_else(|| " ".repeat(w), |v| format!("{:>w$}", v + 1))
                };
                format!("{} {}", f(l.old, wo), f(l.new, wn))
            })
            .collect();
        // Unchanged stretches fold here too.
        let folds: Vec<Range<usize>> = if self.collapse {
            let mut out = Vec::new();
            let mut start = None;
            for (i, l) in lines
                .iter()
                .chain(std::iter::once(&UnifiedLine {
                    old: None,
                    new: None,
                    change: Some(usize::MAX),
                }))
                .enumerate()
            {
                match (l.change, start) {
                    (None, None) => start = Some(i),
                    (Some(_), Some(s)) => {
                        let first = s == 0;
                        let last = i == lines.len();
                        let lead = if first { 0 } else { context() };
                        let tail = if last { 0 } else { context() };
                        if i >= s + lead + tail + 2 {
                            out.push(s + lead..i - tail);
                        }
                        start = None;
                    }
                    _ => {}
                }
            }
            out
        } else {
            Vec::new()
        };
        if let Some(e) = tree.get_mut::<EditorView>(self.unified) {
            e.buffer.set_read_only(false);
            let all = 0..e.buffer.len_chars();
            e.buffer.apply_edits(vec![(all, text)], 0);
            e.buffer.set_read_only(true);
            e.set_line_labels(Some(Rc::new(labels)));
            e.set_backgrounds(line_bg, word_bg);
            e.expand_all();
            for f in &folds {
                e.collapse_labeled(f.start, f.end - 1, format!("{} unchanged lines", f.len()));
            }
            let marks: Vec<(Range<usize>, Paint)> = self
                .changes
                .iter()
                .enumerate()
                .filter_map(|(k, c)| {
                    let a = lines.iter().position(|l| l.change == Some(k))?;
                    let b = lines.iter().rposition(|l| l.change == Some(k))? + 1;
                    Some((a..b, stripe(c.kind).into()))
                })
                .collect();
            e.set_stripe_marks(marks);
        }
        self.unified_lines = lines;
        // Its colours from a parse of the text on a worker (D-299).
        self.parse(tree, self.unified);
    }

    /// Keep the panes level: whichever side scrolled leads; the divider
    /// follows (through each pane's folds).
    fn sync_scrolls(&mut self, tree: &mut WidgetTree, changed: bool) {
        let line_h = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(oxide_editor::LINE_HEIGHT, |e| e.line_height());
        // The aligned layout, again when the diff or a pane's folds change.
        let key = (
            self.version.unwrap_or(0),
            self.fold_gens.0,
            self.fold_gens.1,
        );
        if self.segs_for != Some(key) || changed {
            self.segs_for = Some(key);
            self.segs = self.segments(tree);
        }
        let half = (tree.frame(self.right).h / line_h / 2.0).max(0.0);
        let ls = tree
            .get_mut_quiet::<EditorView>(self.left)
            .map_or(0.0, |e| e.scroll_y);
        let rs = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(0.0, |e| e.scroll_y);
        let (pl, pr) = self.scrolls;
        let dy = self.sink.replace(0.0);
        let mut moved = changed || self.shown.is_none();
        // One position for both (D-300): moved by wheel and trackpad from
        // either pane, else taken from a pane moved another way (its
        // scrollbar, keys, going to a change). Unsynced (S24), each pane
        // keeps its own.
        if !self.options.sync_scroll {
        } else if self.v.is_nan() {
            self.v = v_of(&self.segs, rs / line_h + half, false);
        } else if dy != 0.0 {
            self.v += dy / line_h;
        } else if rs != pr {
            self.v = v_of(&self.segs, rs / line_h + half, false);
        } else if ls != pl {
            self.v = v_of(&self.segs, ls / line_h + half, true);
        }
        if self.options.sync_scroll {
            let end = self.segs.last().map_or(0.0, |g| g.v + g.len());
            self.v = self.v.clamp(half.min(end), end.max(half));
            let (lrow, rrow) = rows_at(&self.segs, self.v);
            moved |= self.scroll(tree, self.left, (lrow - half) * line_h);
            moved |= self.scroll(tree, self.right, (rrow - half) * line_h);
        }
        let ls = tree
            .get_mut_quiet::<EditorView>(self.left)
            .map_or(0.0, |e| e.scroll_y);
        let rs = tree
            .get_mut_quiet::<EditorView>(self.right)
            .map_or(0.0, |e| e.scroll_y);
        self.scrolls = (ls, rs);
        // The divider follows the panes' scrolls and where they sit (they
        // move when laid out), its bands through each pane's folds.
        let (lt, rt) = (tree.frame(self.left).y, tree.frame(self.right).y);
        let shown = Some((ls, rs, lt, rt));
        if moved || shown != self.shown {
            self.shown = shown;
            let bands: Vec<Band> = self
                .changes
                .iter()
                .map(|c| {
                    let l =
                        |tree: &mut WidgetTree, line| y_of(tree, self.left, line as f32, line_h);
                    let r =
                        |tree: &mut WidgetTree, line| y_of(tree, self.right, line as f32, line_h);
                    (
                        l(tree, c.old.start),
                        l(tree, c.old.end),
                        r(tree, c.new.start),
                        r(tree, c.new.end),
                        tint(c.kind).get(),
                        true,
                    )
                })
                .collect();
            let (numbers, numbers_w, style) = self.left_numbers(tree, ls, line_h);
            let relayout = tree
                .get_mut_quiet::<Divider>(self.divider)
                .is_some_and(|d| d.numbers_w != numbers_w);
            if let Some(d) = tree.get_mut::<Divider>(self.divider) {
                d.bands = bands;
                d.left = (ls, lt);
                d.right = (rs, rt);
                d.line = line_h;
                d.numbers = numbers;
                d.numbers_w = numbers_w;
                d.number_style = style;
            }
            if relayout {
                tree.set_needs_layout();
            }
        }
    }

    /// The aligned layout's stretches (D-300), in each pane's rows: each
    /// unchanged stretch and each change, a change as long as its longer
    /// side.
    fn segments(&self, tree: &mut WidgetTree) -> Vec<Seg> {
        let row = |tree: &mut WidgetTree, w: WidgetId, line: usize| -> f32 {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(line as f32, |e| {
                    if line >= e.buffer.line_count() {
                        e.row_count() as f32 + (line - e.buffer.line_count()) as f32
                    } else {
                        e.row_of(line) as f32
                    }
                })
        };
        let count = |tree: &mut WidgetTree, w: WidgetId| {
            tree.get_mut_quiet::<EditorView>(w)
                .map_or(0, |e| e.buffer.line_count())
        };
        let (ln, rn) = (count(tree, self.left), count(tree, self.right));
        let mut out = Vec::new();
        let mut v = 0.0;
        let (mut o, mut n) = (0usize, 0usize);
        let mut push = |tree: &mut WidgetTree, o0: usize, o1: usize, n0: usize, n1: usize| {
            let (l, r) = (row(tree, self.left, o0), row(tree, self.right, n0));
            let (lr, rr) = (row(tree, self.left, o1) - l, row(tree, self.right, n1) - r);
            let g = Seg { v, l, lr, r, rr };
            if g.len() > 0.0 {
                v += g.len();
                out.push(g);
            }
        };
        for c in &self.changes {
            push(tree, o, c.old.start, n, c.new.start);
            push(tree, c.old.start, c.old.end, c.new.start, c.new.end);
            o = c.old.end;
            n = c.new.end;
        }
        push(tree, o, ln, n, rn);
        out
    }

    /// The left pane's numbers for its visible rows (D-300): each row's y
    /// (content px), number and tint; the column's width; the style.
    #[allow(clippy::type_complexity)]
    fn left_numbers(
        &self,
        tree: &mut WidgetTree,
        scroll: f32,
        line_h: f32,
    ) -> (
        Vec<(f32, String, Option<Color>)>,
        f32,
        Option<oxide_render::TextStyle>,
    ) {
        let h = tree.frame(self.left).h;
        let Some(e) = tree.get_mut_quiet::<EditorView>(self.left) else {
            return (Vec::new(), 0.0, None);
        };
        let style = e.number_style();
        // Show Line Numbers off (S24): a narrow column for the tints.
        if !self.options.line_numbers {
            return (Vec::new(), 6.0, Some(style));
        }
        let digits = e.buffer.line_count().to_string().len().max(3) as f32;
        let width = (digits * style.size * 0.62 + 16.0).ceil();
        let first = (scroll / line_h).floor().max(0.0) as usize;
        let last = (((scroll + h) / line_h).ceil() as usize + 1).min(e.row_count());
        let mut out = Vec::new();
        for row in first..last {
            let line = e.line_of_row(row);
            if e.fold_label(line).is_some() {
                continue;
            }
            let tint = self
                .changes
                .iter()
                .find(|c| c.old.contains(&line))
                .map(|c| tint(c.kind).get());
            out.push((row as f32 * line_h, (line + 1).to_string(), tint));
        }
        (out, width, Some(style))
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

/// Where line `line` (fractional) of `editor` is, in content px.
pub(crate) fn y_of(tree: &mut WidgetTree, editor: WidgetId, line: f32, line_h: f32) -> f32 {
    let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
        return line * line_h;
    };
    let n = e.buffer.line_count();
    let whole = line.floor().max(0.0) as usize;
    let row = if whole >= n {
        e.row_count() as f32 + (line - n as f32)
    } else {
        e.row_of(whole) as f32 + line.fract()
    };
    row * line_h
}

pub(crate) type Backgrounds = (Vec<(Range<usize>, Paint)>, Vec<(Range<usize>, Paint)>);

/// Byte range `r` of `text` as chars in the document, `text` starting at
/// char `base`.
fn to_chars(text: &str, base: usize, r: Range<usize>) -> Range<usize> {
    base + text[..r.start].chars().count()..base + text[..r.end].chars().count()
}

/// What changed inside a modified change's lines (bytes in each side's
/// text), as `granularity` says; whitespace-only differences left out when
/// whitespace is ignored.
fn inner_changes(
    a: &str,
    b: &str,
    kind: LineChangeKind,
    granularity: Granularity,
    ws: Whitespace,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if kind != LineChangeKind::Modified {
        return (Vec::new(), Vec::new());
    }
    let (wa, wb) = match granularity {
        Granularity::Words => oxide_git::word_changes(a, b),
        Granularity::Chars => oxide_git::char_changes(a, b),
        Granularity::Lines | Granularity::None => return (Vec::new(), Vec::new()),
        // Line by line (S19): each old line against the new one in its
        // place, the rest of the longer side's lines whole.
        Granularity::Split => {
            let (mut wa, mut wb) = (Vec::new(), Vec::new());
            let (al, bl): (Vec<&str>, Vec<&str>) = (
                a.split_inclusive('\n').collect(),
                b.split_inclusive('\n').collect(),
            );
            let (mut oa, mut ob) = (0, 0);
            for i in 0..al.len().max(bl.len()) {
                match (al.get(i), bl.get(i)) {
                    (Some(x), Some(y)) => {
                        let (ra, rb) = oxide_git::word_changes(x, y);
                        wa.extend(ra.into_iter().map(|r| r.start + oa..r.end + oa));
                        wb.extend(rb.into_iter().map(|r| r.start + ob..r.end + ob));
                    }
                    (Some(x), None) => wa.push(oa..oa + x.len()),
                    (None, Some(y)) => wb.push(ob..ob + y.len()),
                    (None, None) => {}
                }
                oa += al.get(i).map_or(0, |x| x.len());
                ob += bl.get(i).map_or(0, |y| y.len());
            }
            (wa, wb)
        }
    };
    let blank = |t: &str, r: &Range<usize>| t[r.clone()].chars().all(char::is_whitespace);
    match ws {
        Whitespace::Exact => (wa, wb),
        _ => (
            wa.into_iter().filter(|r| !blank(a, r)).collect(),
            wb.into_iter().filter(|r| !blank(b, r)).collect(),
        ),
    }
}

/// Line and inner backgrounds for both sides: (old, new).
pub(crate) fn backgrounds(
    old: &str,
    new: &str,
    changes: &[LineChange],
    granularity: Granularity,
    ws: Whitespace,
) -> (Backgrounds, Backgrounds) {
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
    // Do not highlight (S19): only the gutter's and the divider's marks.
    if granularity == Granularity::None {
        return (o, n);
    }
    for c in changes {
        let color = tint(c.kind);
        o.0.push((c.old.clone(), color.into()));
        n.0.push((c.new.clone(), color.into()));
        let a = olines
            .get(c.old.clone())
            .map(|l| l.concat())
            .unwrap_or_default();
        let b = nlines
            .get(c.new.clone())
            .map(|l| l.concat())
            .unwrap_or_default();
        let (wa, wb) = inner_changes(&a, &b, c.kind, granularity, ws);
        let (ob, nb) = (
            os[c.old.start.min(os.len() - 1)],
            ns[c.new.start.min(ns.len() - 1)],
        );
        o.1.extend(
            wa.into_iter()
                .map(|r| (to_chars(&a, ob, r), MODIFIED_WORD.into())),
        );
        n.1.extend(
            wb.into_iter()
                .map(|r| (to_chars(&b, nb, r), MODIFIED_WORD.into())),
        );
    }
    (o, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The aligned layout (D-300): unchanged stretches move both panes
    /// together; in a change, the shorter side stops at its end while the
    /// longer goes on; a pane's row maps back to where it is.
    #[test]
    fn one_scroll_stops_the_shorter_side() {
        // 3 unchanged rows, then 4 rows inserted on the right, then 5
        // unchanged.
        let segs = [
            Seg {
                v: 0.0,
                l: 0.0,
                lr: 3.0,
                r: 0.0,
                rr: 3.0,
            },
            Seg {
                v: 3.0,
                l: 3.0,
                lr: 0.0,
                r: 3.0,
                rr: 4.0,
            },
            Seg {
                v: 7.0,
                l: 3.0,
                lr: 5.0,
                r: 7.0,
                rr: 5.0,
            },
        ];
        assert_eq!(rows_at(&segs, 2.0), (2.0, 2.0), "together");
        assert_eq!(rows_at(&segs, 5.0), (3.0, 5.0), "the left waits");
        assert_eq!(rows_at(&segs, 9.0), (5.0, 9.0), "together again");
        assert_eq!(rows_at(&segs, 14.0), (10.0, 14.0), "past the end");
        assert_eq!(v_of(&segs, 5.0, false), 5.0);
        assert_eq!(
            v_of(&segs, 4.0, true),
            8.0,
            "left row 4 is after the insertion"
        );
    }

    /// Whitespace compared exactly, trimmed at lines' ends, or ignored
    /// (D-297): the same lines either way.
    #[test]
    fn whitespace_counts_as_asked() {
        let (old, new) = ("a\n  b\nc d\n", "a\nb  \ncd\n");
        assert_eq!(changes(old, new, Whitespace::Exact).len(), 1);
        let trimmed = changes(old, new, Whitespace::Trim);
        assert_eq!(trimmed.len(), 1, "only `c d` / `cd` differ trimmed");
        assert_eq!(trimmed[0].new, 2..3);
        assert!(changes(old, new, Whitespace::Ignore).is_empty());
        // Empty lines too (S19).
        assert_eq!(
            changes("a\nb\n", "a\n\n  \nb\n", Whitespace::Ignore).len(),
            1
        );
        assert!(changes("a\nb\n", "a\n\n  \nb\n", Whitespace::IgnoreEmpty).is_empty());
        assert_eq!(
            changes("a\nb\n", "a\nc\n\nb\n", Whitespace::IgnoreEmpty).len(),
            1
        );
        // Split changes: line by line; Do not highlight: none.
        let m = LineChangeKind::Modified;
        let (sa, sb) = inner_changes(
            "one two\nthree\n",
            "one 2\nthree!\nfour\n",
            m,
            Granularity::Split,
            Whitespace::Exact,
        );
        assert!(!sa.is_empty() && sb.contains(&(13..18)), "{sa:?} {sb:?}");
        let (bo, bn) = backgrounds(
            "a\n",
            "b\n",
            &changes("a\n", "b\n", Whitespace::Exact),
            Granularity::None,
            Whitespace::Exact,
        );
        assert!(bo.0.is_empty() && bn.0.is_empty());
        assert_eq!(normalize("x  y\n z \n", Whitespace::Ignore), "xy\nz\n");
    }

    /// Inside a modified line: words, characters, or nothing (D-297).
    #[test]
    fn modified_lines_highlight_as_asked() {
        let (a, b) = ("let total = 10;\n", "let totals = 12;\n");
        let m = LineChangeKind::Modified;
        let (wa, _) = inner_changes(a, b, m, Granularity::Words, Whitespace::Exact);
        assert_eq!(
            wa.iter().map(|r| &a[r.clone()]).collect::<Vec<_>>(),
            ["total", "10"]
        );
        let (ca, cb) = inner_changes(a, b, m, Granularity::Chars, Whitespace::Exact);
        assert_eq!(ca.iter().map(|r| &a[r.clone()]).collect::<Vec<_>>(), ["0"]);
        assert_eq!(
            cb.iter().map(|r| &b[r.clone()]).collect::<Vec<_>>(),
            ["s", "2"]
        );
        assert!(
            inner_changes(a, b, m, Granularity::Lines, Whitespace::Exact)
                .0
                .is_empty()
        );
        assert!(
            inner_changes(
                a,
                b,
                LineChangeKind::Added,
                Granularity::Words,
                Whitespace::Exact
            )
            .0
            .is_empty()
        );
    }

    /// Unchanged stretches fold with four lines kept round each change,
    /// none kept at the file's ends, short ones left alone (D-297).
    #[test]
    fn unchanged_stretches_fold_with_context() {
        let old: String = (0..40).map(|i| format!("{i}\n")).collect();
        let mut new = old.replace("20\n", "twenty\n");
        new = new.replace("22\n", "22\nextra\n");
        let c = changes(&old, &new, Whitespace::Exact);
        assert_eq!(c.len(), 2);
        let f = foldable(&c, 40, 41);
        // Before line 20: 0..16 (four kept); between 20 and 22: too short;
        // after: from 27 (four kept after 23) to the end.
        assert_eq!(f, [(0..16, 0..16), (27..40, 28..41)]);
        assert!(foldable(&[], 1, 1).is_empty(), "too short to fold");
        assert_eq!(
            foldable(&[], 10, 10),
            [(0..10, 0..10)],
            "no change: all of it"
        );
    }

    fn tab(old: &str, new: &str) -> (WidgetTree, DiffTab) {
        let mut tree = WidgetTree::new();
        let editor = EditorView::new(new, None, Box::new(|_| Vec::new()));
        let tab = DiffTab::new(
            &mut tree,
            old.to_string(),
            "HEAD",
            editor,
            "Yours",
            "src/a.rs",
            Box::new(|_| Vec::new()),
        );
        tree.set_root(tab.container);
        tree.layout((1200.0, 800.0), 2.0, &mut oxide_render::TextSystem::new());
        (tree, tab)
    }

    fn caret_line(tree: &mut WidgetTree, w: WidgetId) -> usize {
        let e = tree.get_mut_quiet::<EditorView>(w).unwrap();
        e.buffer.char_to_line_col(e.buffer.caret()).0
    }

    fn counter(tree: &mut WidgetTree, t: &DiffTab) -> String {
        tree.get_mut_quiet::<Label>(t.counter)
            .unwrap()
            .text()
            .to_string()
    }

    /// A diff opens at its first change, says where it is, and F7 / ⇧F7
    /// move between changes, stopping at the ends (D-297).
    #[test]
    fn it_opens_at_the_first_change_and_steps_through_them() {
        let old: String = (0..60).map(|i| format!("line {i}\n")).collect();
        let new = old
            .replace("line 10\n", "line ten\n")
            .replace("line 30\n", "")
            .replace("line 50\n", "line 50\nadded\n");
        let (mut tree, mut t) = tab(&old, &new);
        t.sync(&mut tree);
        assert_eq!(t.changes.len(), 3);
        assert_eq!(caret_line(&mut tree, t.right), 10, "at the first change");
        assert_eq!(counter(&mut tree, &t), "1 of 3 differences");
        t.go(true);
        t.sync(&mut tree);
        assert_eq!(caret_line(&mut tree, t.right), 30, "where line 30 was");
        assert_eq!(counter(&mut tree, &t), "2 of 3 differences");
        t.go(true);
        t.sync(&mut tree);
        t.go(true);
        t.sync(&mut tree);
        assert_eq!(
            counter(&mut tree, &t),
            "3 of 3 differences",
            "stops at the last"
        );
        t.go(false);
        t.sync(&mut tree);
        assert_eq!(counter(&mut tree, &t), "2 of 3 differences");
        let (mut tree, mut t) = tab("same\n", "same\n");
        t.sync(&mut tree);
        assert_eq!(counter(&mut tree, &t), "No differences");
    }

    /// Unchanged stretches fold in both panes, labelled; one opened in
    /// one pane opens in the other; Collapse Unchanged off opens all.
    #[test]
    fn unchanged_stretches_fold_in_both_panes() {
        let old: String = (0..60).map(|i| format!("line {i}\n")).collect();
        let new = old.replace("line 30\n", "line thirty\n");
        let (mut tree, mut t) = tab(&old, &new);
        t.sync(&mut tree);
        let folds = |tree: &mut WidgetTree, w| {
            tree.get_mut_quiet::<EditorView>(w)
                .unwrap()
                .collapsed_lines()
        };
        assert_eq!(folds(&mut tree, t.left), [(0, 25), (35, 59)]);
        assert_eq!(folds(&mut tree, t.right), [(0, 25), (35, 59)]);
        let e = tree.get_mut_quiet::<EditorView>(t.left).unwrap();
        assert_eq!(e.fold_label(0), Some("26 unchanged lines"));
        // Opened on the right: the left follows.
        tree.get_mut::<EditorView>(t.right).unwrap().expand(35);
        t.sync(&mut tree);
        assert_eq!(folds(&mut tree, t.left), [(0, 25)]);
        t.requests.borrow_mut().collapse = Some(false);
        t.sync(&mut tree);
        assert!(folds(&mut tree, t.left).is_empty() && folds(&mut tree, t.right).is_empty());
    }

    /// Scrolling either pane moves both as one (D-300): together over
    /// unchanged lines, the left waiting while the right passes lines
    /// inserted there.
    #[test]
    fn one_scroll_moves_both_panes() {
        let old: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let inserted: String = (0..20).map(|i| format!("new {i}\n")).collect();
        let new = old.replace("line 50\n", &format!("line 50\n{inserted}"));
        let (mut tree, mut t) = tab(&old, &new);
        t.requests.borrow_mut().collapse = Some(false);
        t.sync(&mut tree);
        t.sync(&mut tree);
        let line_h = tree
            .get_mut_quiet::<EditorView>(t.right)
            .unwrap()
            .line_height();
        let mut seen = Vec::new();
        for _ in 0..120 {
            t.sink.set(t.sink.get() + line_h);
            t.sync(&mut tree);
            seen.push(t.scrolls);
        }
        let moves: Vec<(bool, bool)> = seen
            .windows(2)
            .map(|w| (w[1].0 > w[0].0, w[1].1 > w[0].1))
            .collect();
        assert!(moves.contains(&(true, true)), "together");
        let waits = moves.iter().filter(|m| **m == (false, true)).count();
        assert!(
            (19..=21).contains(&waits),
            "the left waits out the insertion: {waits}"
        );
        // Both reached the end together: the right 20 rows further.
        let (l, r) = *seen.last().unwrap();
        assert!(((r - l) / line_h - 20.0).abs() < 0.01, "{l} {r}");
    }

    /// » puts a change back on the right as it was, as one undo step
    /// (D-297).
    #[test]
    fn a_change_is_put_back_in_one_step() {
        let (mut tree, mut t) = tab("a\nb\nc\n", "a\nB\nnew\nc\n");
        t.sync(&mut tree);
        assert_eq!(t.changes.len(), 1);
        t.requests.borrow_mut().revert.push(0);
        t.sync(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(t.right).unwrap();
        assert_eq!(e.buffer.text(), "a\nb\nc\n");
        e.buffer.undo();
        assert_eq!(e.buffer.text(), "a\nB\nnew\nc\n", "one undo brings it back");
        // The last line, without a newline, put back without one.
        let (mut tree, mut t) = tab("a\nz", "a\ny");
        t.sync(&mut tree);
        t.requests.borrow_mut().revert.push(0);
        t.sync(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(t.right).unwrap();
        assert_eq!(e.buffer.text(), "a\nz");
    }

    /// The unified view: each change's old lines then its new ones, both
    /// line numbers in the gutter, unchanged stretches folded (D-297).
    #[test]
    fn the_unified_view_interleaves_the_sides() {
        let (mut tree, mut t) = tab("a\nb\nc\n", "a\nB\nc\nd\n");
        t.requests.borrow_mut().mode = Some(ViewMode::Unified);
        t.sync(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(t.unified).unwrap();
        assert_eq!(e.buffer.text(), "a\nb\nB\nc\nd");
        let lines: Vec<(Option<usize>, Option<usize>)> =
            t.unified_lines.iter().map(|l| (l.old, l.new)).collect();
        assert_eq!(
            lines,
            [
                (Some(0), Some(0)),
                (Some(1), None),
                (None, Some(1)),
                (Some(2), Some(2)),
                (None, Some(3))
            ]
        );
        assert_eq!(e.number_text(1), "2  ", "an old line: no new number");
        assert_eq!(e.number_text(2), "  2");
        assert!(tree.is_hidden(t.body));
    }

    #[test]
    fn modified_lines_get_word_highlights() {
        let old = "a\nlet x = 1;\nz\n";
        let new = "a\nlet y = 1;\nz\n";
        let changes = oxide_git::line_changes(old, new);
        let ((ol, ow), (nl, nw)) =
            backgrounds(old, new, &changes, Granularity::Words, Whitespace::Exact);
        assert_eq!(ol, [(1..2, Paint::from(MODIFIED))]);
        assert_eq!(nl, [(1..2, Paint::from(MODIFIED))]);
        // `x` is char 6 of the old text, `y` of the new.
        assert_eq!(ow[0].0, 6..7);
        assert_eq!(nw[0].0, 6..7);
    }
}
