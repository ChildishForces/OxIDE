//! What a thing in a list looks like when a line of text isn't enough: a
//! change, a file, a remote. A [`CardRow`] says it (what leads it, its
//! title and tags, a quieter second line, a note at the end);
//! [`ListView::cards`](super::ListView::cards) lists them, and a [`Card`]
//! shows one on its own. [`IconBadge`] is the tinted icon that opens a
//! dialog or a card.

use oxide_render::{Color, Icon, Quad, Rect, ShapedLine};
use taffy::{Dimension, Size, Style};

use super::basic::ui_style;
use crate::kit::{AccessCx, DrawCx, MeasureCx, Widget};
use crate::theme::{self, Paint};

/// A card row's height, and its corners.
pub const CARD_ROW: f32 = 46.0;
pub(super) const CARD_RADIUS: f32 = 6.0;
/// From a card's edge to what leads it, and from that to the title.
const PAD: f32 = 12.0;
const LEAD_GAP: f32 = 10.0;
const ICON: f32 = 16.0;
const TILE: f32 = 28.0;
const DOT: f32 = 10.0;
const DETAIL_SIZE: f32 = 11.5;
const LINE_GAP: f32 = 2.0;
/// A tag: its text, the room beside it, its height, and between two.
const TAG_SIZE: f32 = 11.0;
const TAG_PAD: f32 = 6.0;
const TAG_H: f32 = 17.0;
const TAG_GAP: f32 = 5.0;
/// How much of a tint's color is behind what it tints.
const TINT: f32 = 0.16;

fn tint(color: Color) -> Color {
    Color {
        a: color.a * TINT,
        ..color
    }
}

/// Under a tint on the focused selection: what the tint is on elsewhere, so
/// that its text is as easy to read there.
fn ground(cx: &mut DrawCx, r: Rect, round: f32, strong: bool) {
    if strong {
        let fill = Quad::fill(r, theme::PANEL.get());
        cx.scene.quad(fill.rounded(round));
    }
}

/// What leads a card.
#[derive(Clone, Default)]
pub enum Lead {
    #[default]
    None,
    Icon(Icon),
    /// A commit on its line, as the log draws it: `ring` for the current
    /// one, and whether the line goes on above and below.
    Dot {
        color: Paint,
        ring: bool,
        above: bool,
        below: bool,
    },
    /// A letter on a tinted square.
    Tile(char, Paint),
}

/// A word in a tinted pill after the title: a branch, a state.
#[derive(Clone)]
pub struct Tag {
    pub text: String,
    pub color: Paint,
}

impl Tag {
    pub fn new(text: impl Into<String>, color: impl Into<Paint>) -> Self {
        Self {
            text: text.into(),
            color: color.into(),
        }
    }
}

/// A card: only the title is needed. The title is cut with "…" before its
/// tags and the note are.
#[derive(Clone, Default)]
pub struct CardRow {
    pub lead: Lead,
    pub title: String,
    pub tags: Vec<Tag>,
    /// The second line.
    pub detail: String,
    /// Quiet, at the right end.
    pub note: String,
    /// A checkbox before it all.
    pub check: Option<bool>,
}

impl CardRow {
    /// What a screen reader says.
    pub fn spoken(&self) -> String {
        let tags = self.tags.iter().map(|t| t.text.as_str());
        let all = std::iter::once(self.title.as_str()).chain(tags);
        let all = all.chain([self.detail.as_str(), self.note.as_str()]);
        let all: Vec<&str> = all.filter(|t| !t.is_empty()).collect();
        all.join(", ")
    }
}

/// A card's lines as shaped, for a width and a scale.
#[derive(Default)]
pub(super) struct CardLines {
    key: Option<(f32, f32, bool)>,
    title: Option<ShapedLine>,
    detail: Option<ShapedLine>,
    note: Option<ShapedLine>,
    tags: Vec<ShapedLine>,
}

fn shape(cx: &mut DrawCx, text: &str, size: f32, color: Color, room: f32) -> Option<ShapedLine> {
    if text.is_empty() {
        return None;
    }
    let (style, s) = (ui_style(size), cx.scale);
    let line = cx.text.shape_line(text, &[], color, &style, s);
    Some(if line.width / s > room {
        super::popup::elide(cx.text, text, room.max(0.0), color, false, &style, s)
    } else {
        line
    })
}

/// Draw `card` in `r`, its content from `indent` in. `strong`: on the
/// focused selection, where quiet text would be hard to read.
pub(super) fn draw_card(
    cx: &mut DrawCx,
    r: Rect,
    indent: f32,
    card: &CardRow,
    lines: &mut CardLines,
    strong: bool,
) {
    let s = cx.scale;
    let snap = |v: f32| (v * s).round() / s;
    let middle = r.y + r.h / 2.0;
    let mut x = r.x + PAD + indent;
    cx.scene.push_clip(r);
    match &card.lead {
        Lead::None => {}
        Lead::Icon(icon) => {
            let at = (snap(x), snap(middle - ICON / 2.0));
            cx.text.paint_icon(cx.scene, icon, at, ICON, 1.0);
            x += ICON + LEAD_GAP;
        }
        Lead::Dot {
            color,
            ring,
            above,
            below,
        } => {
            let c = color.get();
            let dot = Rect::new(snap(x), snap(middle - DOT / 2.0), DOT, DOT);
            let line = |y: f32, h: f32| Rect::new(dot.x + DOT / 2.0 - 1.0, y, 2.0, h);
            if *above {
                cx.scene.quad(Quad::fill(line(r.y, dot.y - r.y), c));
            }
            if *below {
                let from = dot.y + DOT;
                cx.scene.quad(Quad::fill(line(from, r.y + r.h - from), c));
            }
            let quad = match ring {
                true => Quad::fill(dot, Color::TRANSPARENT).border(2.0, c),
                false => Quad::fill(dot, c),
            };
            cx.scene.quad(quad.rounded(DOT / 2.0));
            x += DOT + LEAD_GAP + 2.0;
        }
        Lead::Tile(letter, color) => {
            let c = color.get();
            let tile = Rect::new(snap(x), snap(middle - TILE / 2.0), TILE, TILE);
            ground(cx, tile, 7.0, strong);
            cx.scene.quad(Quad::fill(tile, tint(c)).rounded(7.0));
            let mut style = ui_style(14.0);
            style.weight = 700.0;
            let line = cx.text.shape_line(&letter.to_string(), &[], c, &style, s);
            let at = (
                tile.x + (TILE - line.width / s) / 2.0,
                snap(tile.y + (TILE - line.height / s) / 2.0),
            );
            cx.text.paint_line(cx.scene, &line, at);
            x += TILE + LEAD_GAP;
        }
    }
    let right = r.x + r.w - PAD;
    let key = (right - x, s, strong);
    if lines.key != Some(key) {
        let quiet = match strong {
            true => theme::UI_TEXT_LABEL.get(),
            false => theme::UI_TEXT_SECONDARY.get(),
        };
        let width = |l: &ShapedLine| l.width / s;
        let mut room = right - x;
        let note = shape(cx, &card.note, DETAIL_SIZE, quiet, room * 0.4);
        room -= note.as_ref().map_or(0.0, |n| width(n) + LEAD_GAP);
        let detail = shape(cx, &card.detail, DETAIL_SIZE, quiet, room);
        let mut tags = Vec::new();
        for tag in &card.tags {
            let line = shape(cx, &tag.text, TAG_SIZE, tag.color.get(), room * 0.4);
            let Some(line) = line else { continue };
            let takes = width(&line) + 2.0 * TAG_PAD + TAG_GAP;
            // The title keeps a third of the row.
            if room - takes < (right - x) * 0.33 {
                break;
            }
            room -= takes;
            tags.push(line);
        }
        let title = shape(
            cx,
            &card.title,
            theme::UI_FONT_SIZE,
            theme::UI_TEXT.get(),
            room - TAG_GAP,
        );
        *lines = CardLines {
            key: Some(key),
            title,
            detail,
            note,
            tags,
        };
    }
    let height = |l: &Option<ShapedLine>| l.as_ref().map_or(0.0, |l| l.height / s);
    let (th, dh) = (height(&lines.title), height(&lines.detail));
    let gap = if dh > 0.0 { LINE_GAP } else { 0.0 };
    let top = snap(middle - (th + gap + dh) / 2.0);
    let mut end = x;
    if let Some(title) = &lines.title {
        cx.text.paint_line(cx.scene, title, (x, top));
        end += title.width / s + TAG_GAP + 3.0;
    }
    for (line, tag) in lines.tags.iter().zip(&card.tags) {
        let w = line.width / s + 2.0 * TAG_PAD;
        let pill = Rect::new(snap(end), snap(top + (th - TAG_H) / 2.0), snap(w), TAG_H);
        ground(cx, pill, TAG_H / 2.0, strong);
        cx.scene
            .quad(Quad::fill(pill, tint(tag.color.get())).rounded(TAG_H / 2.0));
        let y = snap(pill.y + (TAG_H - line.height / s) / 2.0);
        cx.text.paint_line(cx.scene, line, (pill.x + TAG_PAD, y));
        end += w + TAG_GAP;
    }
    if let Some(detail) = &lines.detail {
        cx.text
            .paint_line(cx.scene, detail, (x, snap(top + th + gap)));
    }
    if let Some(note) = &lines.note {
        let at = (right - note.width / s, snap(middle - note.height / s / 2.0));
        cx.text.paint_line(cx.scene, note, at);
    }
    cx.scene.pop_clip();
}

/// One card on its own: what a dialog is about.
pub struct Card {
    card: CardRow,
    lines: CardLines,
    /// On a background of its own, bordered.
    framed: bool,
}

impl Card {
    pub fn new(card: CardRow) -> Self {
        Self {
            card,
            lines: CardLines::default(),
            framed: true,
        }
    }

    /// No background: one of several in a frame of their owner's.
    pub fn bare(mut self) -> Self {
        self.framed = false;
        self
    }

    /// Show another. Through `tree.get_mut`, which repaints it.
    pub fn set(&mut self, card: CardRow) {
        self.card = card;
        self.lines = CardLines::default();
    }
}

impl Widget for Card {
    fn theme_changed(&mut self) {
        self.lines = CardLines::default();
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(CARD_ROW),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        if self.framed {
            cx.scene.quad(
                Quad::fill(b, theme::CARD.get())
                    .rounded(CARD_RADIUS + 2.0)
                    .border(1.0, theme::BORDER_STRONG.get()),
            );
        }
        draw_card(cx, b, 0.0, &self.card, &mut self.lines, false);
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_value(self.card.spoken());
    }

    crate::impl_as_any!();
}

/// An icon in a circle tinted with a color: what a dialog is about, at a
/// glance.
pub struct IconBadge {
    icon: Icon,
    color: Paint,
    size: f32,
}

impl IconBadge {
    pub fn new(icon: &Icon, color: impl Into<Paint>) -> Self {
        Self {
            icon: icon.clone(),
            color: color.into(),
            size: 36.0,
        }
    }

    /// Its circle's width; the icon is half that.
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl Widget for IconBadge {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::length(self.size),
                height: Dimension::length(self.size),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (self.size, self.size)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene
            .quad(Quad::fill(b, tint(self.color.get())).rounded(self.size / 2.0));
        let side = (self.size / 2.0).round();
        let inset = (self.size - side) / 2.0;
        let at = (b.x + inset, b.y + inset);
        cx.text.paint_icon(cx.scene, &self.icon, at, side, 1.0);
    }

    /// Decoration: the title beside it says it.
    fn accessibility(&mut self, _cx: &mut AccessCx) {}

    crate::impl_as_any!();
}

/// A [`Tag`] on its own, in a row of widgets.
pub struct Pill(pub Tag);

impl Widget for Pill {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let (style, s) = (ui_style(TAG_SIZE), cx.scale);
        let line = cx
            .text
            .shape_line(&self.0.text, &[], self.0.color.get(), &style, s);
        ((line.width / s + 2.0 * TAG_PAD).ceil(), TAG_H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let (b, s, color) = (cx.bounds(), cx.scale, self.0.color.get());
        cx.scene.quad(Quad::fill(b, tint(color)).rounded(b.h / 2.0));
        if let Some(line) = shape(cx, &self.0.text, TAG_SIZE, color, b.w) {
            let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &line, (b.x + TAG_PAD, y));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_value(self.0.text.as_str());
    }

    crate::impl_as_any!();
}
