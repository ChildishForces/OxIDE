//! An agent's questions to you (D-322), as OpenIDEA's question card: a
//! form the agent sends (`elicitation/create`; the Claude Code adapter
//! sends its AskUserQuestion tool's questions so) shown in a card above
//! the composer. Several questions are tabs; each is its text and its
//! options as cards (a radio or a check box, the label, "Recommended",
//! the description, the key that picks it), then "Other" with a field to
//! type an answer. Skip, Previous, "1 / 2", Next and Submit under them.
//! Keys: 1–9 pick, ↑↓ move, Space picks, ←→ change question, Enter
//! submits once every question has an answer, Escape skips.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_acp::{ElicitField, FieldKind};
use oxide_render::{Color, Quad, Rect, ShapedLine, SpanStyle, TextStyle};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, TextField, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use serde_json::{Map, Value, json};

// OpenIDEA's dark tokens, as its question card uses them.
const CARD_BG: oxide_ui::theme::Token = oxide_ui::theme::CARD;
const CARD_BORDER: oxide_ui::theme::Token = oxide_ui::theme::BORDER_STRONG;
const OPTION_BORDER: oxide_ui::theme::Token = oxide_ui::theme::SEPARATOR;
const OPTION_FILL: oxide_ui::theme::Token = oxide_ui::theme::FILL_SUBTLE;
const ACCENT: oxide_ui::theme::Token = oxide_ui::theme::ACCENT;
const STRONG: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT;
const LABEL: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_LABEL;
const MUTED: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_MUTED;
const SUBTLE: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_SUBTLE;
const CONTROL_BG: oxide_ui::theme::Token = oxide_ui::theme::DIALOG;
const CONTROL_EDGE: oxide_ui::theme::Token = oxide_ui::theme::AGENT_CONTROL_EDGE;
const TAB_ON: oxide_ui::theme::Token = oxide_ui::theme::TAB_FOCUSED;
const TAB_ON_EDGE: oxide_ui::theme::Token = oxide_ui::theme::TAB_FOCUSED_BORDER;
const TAB_IDLE: oxide_ui::theme::Token = oxide_ui::theme::TAB_SELECTED;
const TAB_HOVER: oxide_ui::theme::Token = oxide_ui::theme::HOVER_STRONG;

const TAB_H: f32 = 28.0;
const GAP: f32 = 12.0;
const ROW_GAP: f32 = 2.0;
const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 8.0;
const CONTROL: f32 = 16.0;
const KEY_W: f32 = 18.0;
/// "Other"'s field: its height, and the space above it.
const FIELD_H: f32 = 28.0;
const FIELD_GAP: f32 = 6.0;
/// The card's padding.
const CARD_PAD: f32 = 12.0;
/// The field's indent: past the options' controls.
const FIELD_INDENT: f32 = 30.0;
const RECOMMENDED: &str = " (Recommended)";

/// An option.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Opt {
    /// What's answered.
    value: Value,
    label: String,
    description: Option<String>,
    recommended: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Single,
    Multi,
    /// Typed (text, or a number).
    Text {
        number: bool,
    },
}

/// A question.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Question {
    key: String,
    header: Option<String>,
    text: String,
    options: Vec<Opt>,
    kind: Kind,
    /// Where an answer of your own goes ("Other"), if the form has a
    /// place for it; a typed question's own key.
    other: Option<String>,
}

impl Question {
    /// Its tab's label: the header, else the question.
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    fn tab(&self) -> &str {
        self.header
            .as_deref()
            .filter(|h| !h.trim().is_empty())
            .unwrap_or(&self.text)
    }

    /// The rows: the options, then "Other" (typed questions have none:
    /// the field shows at once).
    fn rows(&self) -> usize {
        self.options.len() + usize::from(self.has_other_row())
    }

    fn has_other_row(&self) -> bool {
        self.other.is_some() && !matches!(self.kind, Kind::Text { .. })
    }
}

/// The questions of a form: each choice with the free-text field after it
/// that's its "Other" (`<key>_custom`, or titled "Other"); a lone text or
/// number field a typed question; yes/no a choice. A single question's
/// text is the form's message when its field has no description.
pub(super) fn questions(message: &str, fields: &[ElicitField]) -> Vec<Question> {
    let mut out: Vec<Question> = Vec::new();
    let mut i = 0;
    let single = fields.iter().filter(|f| !is_other_of(f, None)).count() == 1;
    while i < fields.len() {
        let f = &fields[i];
        let text = f
            .description
            .clone()
            .filter(|d| !d.trim().is_empty())
            .or_else(|| (single && !message.is_empty()).then(|| message.to_string()))
            .or_else(|| f.title.clone())
            .unwrap_or_else(|| f.key.clone());
        let mut q = Question {
            key: f.key.clone(),
            header: f.title.clone(),
            text,
            options: Vec::new(),
            kind: Kind::Single,
            other: None,
        };
        match &f.kind {
            FieldKind::Choice { options, multi } => {
                q.kind = if *multi { Kind::Multi } else { Kind::Single };
                q.options = options
                    .iter()
                    .map(|o| {
                        let recommended = o.title.ends_with(RECOMMENDED);
                        Opt {
                            value: Value::String(o.value.clone()),
                            label: o.title.trim_end_matches(RECOMMENDED).to_string(),
                            description: o.description.clone(),
                            recommended,
                        }
                    })
                    .collect();
                if let Some(next) = fields.get(i + 1)
                    && is_other_of(next, Some(&f.key))
                {
                    q.other = Some(next.key.clone());
                    i += 1;
                }
            }
            FieldKind::Bool => {
                q.options = [("Yes", true), ("No", false)]
                    .into_iter()
                    .map(|(l, v)| Opt {
                        value: Value::Bool(v),
                        label: l.into(),
                        description: None,
                        recommended: false,
                    })
                    .collect();
            }
            FieldKind::Text | FieldKind::Number => {
                q.kind = Kind::Text {
                    number: f.kind == FieldKind::Number,
                };
                q.other = Some(f.key.clone());
            }
        }
        out.push(q);
        i += 1;
    }
    out
}

/// Whether `f` is the free-text "Other" of the choice `of` (any choice
/// when `None`).
fn is_other_of(f: &ElicitField, of: Option<&str>) -> bool {
    if f.kind != FieldKind::Text {
        return false;
    }
    let named = f
        .key
        .strip_suffix("_custom")
        .is_some_and(|base| of.is_none_or(|o| o == base));
    named || (of.is_some() && f.title.as_deref() == Some("Other"))
}

/// Your answer to a question so far.
#[derive(Clone, Debug, Default, PartialEq)]
struct Picks {
    picked: Vec<usize>,
    other: bool,
    text: String,
}

/// What the card ended with.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Outcome {
    /// Submitted: the form's content and a line for the log.
    Submit(Map<String, Value>, String),
    Skip,
}

/// The card's state, shared by its widgets.
#[derive(Debug)]
pub(super) struct Form {
    questions: Vec<Question>,
    picks: Vec<Picks>,
    page: usize,
    /// The keyboard's row on each page.
    cursor: Vec<usize>,
    /// Bumped when what's shown changes (the owner shows "Other"'s field).
    version: u64,
    /// "Other" just picked: its field should take the focus.
    focus_other: bool,
    /// Where the body put "Other"'s field (from its top), for the version
    /// and page it was laid out for.
    field_y: Option<(u64, usize, f32)>,
    outcome: Option<Outcome>,
}

impl Form {
    pub(super) fn new(questions: Vec<Question>) -> Self {
        let n = questions.len();
        Self {
            questions,
            picks: vec![Picks::default(); n],
            page: 0,
            cursor: vec![0; n],
            version: 0,
            focus_other: false,
            field_y: None,
            outcome: None,
        }
    }

    /// Pick (or unpick) row `row` of question `qi`: a radio's alone, a
    /// check box's beside the others; "Other" as a row too.
    fn toggle(&mut self, qi: usize, row: usize) {
        let q = &self.questions[qi];
        if row >= q.rows() {
            return;
        }
        let multi = q.kind == Kind::Multi;
        let other_row = row == q.options.len();
        let p = &mut self.picks[qi];
        if other_row {
            if multi {
                p.other = !p.other;
            } else {
                p.other = true;
                p.picked.clear();
            }
            self.focus_other = p.other;
        } else if multi {
            match p.picked.iter().position(|&r| r == row) {
                Some(i) => {
                    p.picked.remove(i);
                }
                None => p.picked.push(row),
            }
        } else {
            p.picked = vec![row];
            p.other = false;
        }
        self.cursor[qi] = row;
        self.version += 1;
    }

    fn answered(&self, qi: usize) -> bool {
        let (q, p) = (&self.questions[qi], &self.picks[qi]);
        match q.kind {
            Kind::Text { number } => {
                let t = p.text.trim();
                !t.is_empty() && (!number || t.parse::<f64>().is_ok())
            }
            _ => {
                let other_ok = !p.other || !p.text.trim().is_empty();
                other_ok && (!p.picked.is_empty() || p.other)
            }
        }
    }

    /// Every question answered (and no "Other" left empty).
    pub(super) fn complete(&self) -> bool {
        (0..self.questions.len()).all(|i| self.answered(i))
    }

    /// The form's content, as the agent asked for it.
    fn content(&self) -> Map<String, Value> {
        let mut m = Map::new();
        for (q, p) in self.questions.iter().zip(&self.picks) {
            let values: Vec<Value> = p
                .picked
                .iter()
                .map(|&r| q.options[r].value.clone())
                .collect();
            match q.kind {
                Kind::Text { number } => {
                    let t = p.text.trim();
                    let v = if number {
                        t.parse::<f64>().map(|n| json!(n)).unwrap_or(json!(t))
                    } else {
                        json!(t)
                    };
                    m.insert(q.key.clone(), v);
                }
                Kind::Multi => {
                    if !values.is_empty() {
                        m.insert(q.key.clone(), Value::Array(values));
                    }
                }
                Kind::Single => {
                    if let Some(v) = values.into_iter().next() {
                        m.insert(q.key.clone(), v);
                    }
                }
            }
            if p.other
                && let Some(k) = &q.other
                && !matches!(q.kind, Kind::Text { .. })
            {
                m.insert(k.clone(), json!(p.text.trim()));
            }
        }
        m
    }

    /// What you answered, for the log: each question's answers joined
    /// with ", ", the questions with "; " (OpenIDEA's).
    fn summary(&self) -> String {
        self.questions
            .iter()
            .zip(&self.picks)
            .map(|(q, p)| {
                let mut items: Vec<String> = p
                    .picked
                    .iter()
                    .map(|&r| q.options[r].label.clone())
                    .collect();
                if (p.other || matches!(q.kind, Kind::Text { .. })) && !p.text.trim().is_empty() {
                    items.push(p.text.trim().to_string());
                }
                items.join(", ")
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// The first question's text: the log's line for the card.
    pub(super) fn title(&self) -> String {
        self.questions
            .first()
            .map_or_else(String::new, |q| q.text.clone())
    }

    fn submit(&mut self) {
        if self.complete() {
            self.outcome = Some(Outcome::Submit(self.content(), self.summary()));
        }
    }

    /// Whether question `qi` shows the field for a typed answer.
    fn field_shown(&self, qi: usize) -> bool {
        matches!(self.questions[qi].kind, Kind::Text { .. }) || self.picks[qi].other
    }

    fn set_page(&mut self, page: usize) {
        if page < self.questions.len() && page != self.page {
            self.page = page;
            self.version += 1;
        }
    }
}

/// The card's surface and its keys: Enter submits once complete, Escape
/// skips (from its field too).
struct CardFrame {
    form: Rc<RefCell<Form>>,
}

impl Widget for CardFrame {
    fn style(&self) -> Style {
        let p = LengthPercentage::length(GAP);
        Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            gap: oxide_ui::kit::taffy::Size {
                width: p,
                height: p,
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(8.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(
            Quad::fill(b, CARD_BG.get())
                .rounded(4.0)
                .border(1.0, CARD_BORDER.get()),
        );
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let mut f = self.form.borrow_mut();
        if *action == actions::CANCEL {
            f.outcome = Some(Outcome::Skip);
        } else if *action == actions::INSERT_NEWLINE {
            f.submit();
        } else {
            return false;
        }
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::CANCEL || *action == actions::INSERT_NEWLINE
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Form);
        cx.node.set_label(self.form.borrow().title());
    }

    oxide_ui::impl_as_any!();
}

/// Where the body's parts are (relative to its top left).
#[derive(Default)]
struct Geo {
    tabs: Vec<Rect>,
    legend_y: f32,
    rows: Vec<Rect>,
    /// "Other"'s field, under the last row, when shown.
    field_y: Option<f32>,
    height: f32,
}

/// What the pointer is over.
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Tab(usize),
    Row(usize),
}

fn small() -> TextStyle {
    ui_style(12.0)
}

/// The tabs, the question and its options, drawn as OpenIDEA's.
struct QuestionBody {
    form: Rc<RefCell<Form>>,
    /// The field's place last drawn for (a frame asked when it moves).
    published: Option<(u64, usize, f32)>,
    hover: Option<Hit>,
    geo: Geo,
    bounds: Rect,
}

impl QuestionBody {
    /// The legend's shaped text (and its header tag), wrapped to `w`.
    fn legend(
        text: &mut oxide_render::TextSystem,
        q: &Question,
        tabs: bool,
        w: f32,
        scale: f32,
    ) -> (Option<ShapedLine>, ShapedLine) {
        // With tabs, the header is the tab's label already.
        let tag = q
            .header
            .as_deref()
            .filter(|h| !tabs && !h.trim().is_empty() && *h != q.text)
            .map(|h| text.shape_line(h, &[], MUTED.get(), &small(), scale));
        let tag_w = tag.as_ref().map_or(0.0, |t| t.width / scale + 12.0 + 8.0);
        let line = text.shape_block(
            &q.text,
            &[] as &[(std::ops::Range<usize>, SpanStyle)],
            STRONG.get(),
            &ui_style(13.0),
            scale,
            (w - tag_w).max(40.0),
        );
        (tag, line)
    }

    /// A row's label (with "Recommended" after it) and description,
    /// wrapped to the row's text width.
    fn row_text(
        text: &mut oxide_render::TextSystem,
        q: &Question,
        r: usize,
        w: f32,
        scale: f32,
    ) -> (ShapedLine, Option<ShapedLine>, Option<ShapedLine>) {
        let inner = (w - 2.0 * PAD_X - CONTROL - 8.0 - KEY_W - 8.0).max(40.0);
        let (label, desc, rec) = match q.options.get(r) {
            Some(o) => (o.label.as_str(), o.description.as_deref(), o.recommended),
            None => ("Other", None, false),
        };
        let rec = rec.then(|| text.shape_line("Recommended", &[], MUTED.get(), &small(), scale));
        let rec_w = rec.as_ref().map_or(0.0, |t| t.width / scale + 12.0 + 8.0);
        let label = text.shape_block(
            label,
            &[] as &[(std::ops::Range<usize>, SpanStyle)],
            LABEL.get(),
            &ui_style(13.0),
            scale,
            (inner - rec_w).max(40.0),
        );
        let desc = desc.filter(|d| !d.trim().is_empty()).map(|d| {
            text.shape_block(
                d,
                &[] as &[(std::ops::Range<usize>, SpanStyle)],
                MUTED.get(),
                &small(),
                scale,
                inner,
            )
        });
        (label, desc, rec)
    }

    /// Question `qi`'s layout `w` wide.
    fn geo(form: &Form, text: &mut oxide_render::TextSystem, qi: usize, w: f32, scale: f32) -> Geo {
        let q = &form.questions[qi];
        let n = form.questions.len();
        let mut g = Geo::default();
        let mut y = 0.0;
        if n > 1 {
            let mut x = 0.0;
            for (i, q) in form.questions.iter().enumerate() {
                let l = text.shape_line(q.tab(), &[], STRONG.get(), &ui_style(13.0), scale);
                let check = if form.answered(i) { 12.0 + 4.0 } else { 0.0 };
                let tw = (l.width / scale + 20.0 + check).min(220.0);
                g.tabs.push(Rect::new(x, 0.0, tw, TAB_H));
                x += tw + 2.0;
            }
            y += TAB_H + GAP;
        }
        g.legend_y = y;
        let (_, legend) = Self::legend(text, q, n > 1, w, scale);
        y += legend.height / scale + 6.0;
        for r in 0..q.rows() {
            let (label, desc, _) = Self::row_text(text, q, r, w, scale);
            let h = PAD_Y
                + (label.height / scale).max(CONTROL)
                + desc.map_or(0.0, |d| 2.0 + d.height / scale)
                + PAD_Y;
            g.rows.push(Rect::new(0.0, y, w, h));
            y += h + ROW_GAP;
        }
        y -= if q.rows() > 0 { ROW_GAP } else { 0.0 };
        if form.field_shown(qi) {
            y += FIELD_GAP;
            g.field_y = Some(y);
            y += FIELD_H;
        }
        g.height = y;
        g
    }

    fn hit(&self, pos: (f32, f32)) -> Option<Hit> {
        let (x, y) = (pos.0 - self.bounds.x, pos.1 - self.bounds.y);
        let inside = |r: &Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
        if let Some(i) = self.geo.tabs.iter().position(inside) {
            return Some(Hit::Tab(i));
        }
        self.geo.rows.iter().position(inside).map(Hit::Row)
    }
}

impl Widget for QuestionBody {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    /// As tall as its tallest question, so paging doesn't move the card.
    fn measure(&mut self, cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let w = width.unwrap_or(600.0);
        let mut form = self.form.borrow_mut();
        let geos: Vec<Geo> = (0..form.questions.len())
            .map(|i| Self::geo(&form, cx.text, i, w, cx.scale))
            .collect();
        let h = geos.iter().map(|g| g.height).fold(0.0, f32::max);
        // Where "Other"'s field goes now: the owner shows it there.
        let (v, page) = (form.version, form.page);
        form.field_y = geos[page].field_y.map(|y| (v, page, y));
        (w, h.ceil())
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        let snap = |v: f32| (v * s).round() / s;
        let focused = cx.is_focused() && cx.is_window_focused();
        let form = self.form.borrow();
        let qi = form.page;
        let q = &form.questions[qi];
        let n = form.questions.len();
        self.geo = Self::geo(&form, cx.text, qi, b.w, s);
        // The field's place is known now: a frame for the owner to show
        // it there.
        let place = self.geo.field_y.map(|y| (form.version, qi, y));
        if place.is_some() && place != self.published {
            self.published = place;
            cx.set_needs_display_at(std::time::Instant::now());
        }
        let at = |r: &Rect| Rect::new(b.x + r.x, b.y + r.y, r.w, r.h);
        // Tabs: the current one filled, answered ones checked.
        for (i, r) in self.geo.tabs.iter().enumerate() {
            let r = at(r);
            if i == qi {
                let (fill, edge) = if focused {
                    (TAB_ON, TAB_ON_EDGE)
                } else {
                    (TAB_IDLE, CARD_BORDER)
                };
                cx.scene.quad(
                    Quad::fill(r, fill.get())
                        .rounded(6.0)
                        .border(1.0, edge.get()),
                );
            } else if self.hover == Some(Hit::Tab(i)) {
                cx.scene.quad(Quad::fill(r, TAB_HOVER.get()).rounded(6.0));
            }
            let mut x = r.x + 10.0;
            if form.answered(i) {
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::actions_checked(),
                    (x, snap(r.y + (r.h - 12.0) / 2.0)),
                    12.0,
                    1.0,
                );
                x += 16.0;
            }
            let l = cx.text.shape_line(
                form.questions[i].tab(),
                &[],
                STRONG.get(),
                &ui_style(13.0),
                s,
            );
            cx.scene
                .push_clip(Rect::new(x, r.y, r.x + r.w - 10.0 - x, r.h));
            cx.text
                .paint_line(cx.scene, &l, (x, snap(r.y + (r.h - l.height / s) / 2.0)));
            cx.scene.pop_clip();
        }
        // The question, its header as a tag before it.
        let (tag, legend) = Self::legend(cx.text, q, n > 1, b.w, s);
        let ly = b.y + self.geo.legend_y;
        let mut lx = b.x;
        if let Some(t) = tag {
            let th = t.height / s + 2.0;
            let tr = Rect::new(lx, ly, t.width / s + 12.0, th);
            cx.scene
                .quad(Quad::fill(tr, OPTION_FILL.get()).rounded(4.0));
            cx.text.paint_line(cx.scene, &t, (lx + 6.0, snap(ly + 1.0)));
            lx += tr.w + 8.0;
        }
        cx.text.paint_line(cx.scene, &legend, (lx, snap(ly)));
        // The options, then "Other".
        let p = &form.picks[qi];
        for (r, rect) in self.geo.rows.iter().enumerate() {
            let rect = at(rect);
            let other = r == q.options.len();
            let on = if other {
                p.other
            } else {
                p.picked.contains(&r)
            };
            let hot = self.hover == Some(Hit::Row(r)) || (focused && form.cursor[qi] == r);
            let (fill, edge) = match (on, hot) {
                (true, _) => (Some(OPTION_FILL), ACCENT),
                (false, true) => (Some(OPTION_FILL), CARD_BORDER),
                _ => (None, OPTION_BORDER),
            };
            cx.scene.quad(
                Quad::fill(rect, fill.map_or(Color::TRANSPARENT, |f| f.get()))
                    .rounded(4.0)
                    .border(1.0, edge.get()),
            );
            let (label, desc, rec) = Self::row_text(cx.text, q, r, b.w, s);
            let lh = label.height / s;
            let first = lh.min(ui_line(s, cx.text));
            // The control, centred on the label's first line.
            let cy = snap(rect.y + PAD_Y + (first - CONTROL) / 2.0);
            let c = Rect::new(rect.x + PAD_X, cy, CONTROL, CONTROL);
            let multi = q.kind == Kind::Multi;
            let radius = if multi { 3.0 } else { CONTROL / 2.0 };
            if on {
                cx.scene.quad(Quad::fill(c, ACCENT.get()).rounded(radius));
                if multi {
                    cx.text.paint_icon(
                        cx.scene,
                        oxide_ui::icons::actions_checked(),
                        (c.x + 2.0, c.y + 2.0),
                        12.0,
                        1.0,
                    );
                } else {
                    let d = Rect::new(c.x + 5.0, c.y + 5.0, 6.0, 6.0);
                    cx.scene
                        .quad(Quad::fill(d, oxide_ui::theme::TEXT_ON_ACCENT.get()).rounded(3.0));
                }
            } else {
                cx.scene.quad(
                    Quad::fill(c, CONTROL_BG.get())
                        .rounded(radius)
                        .border(1.0, CONTROL_EDGE.get()),
                );
            }
            let tx = c.x + CONTROL + 8.0;
            let ty = rect.y + PAD_Y;
            cx.text.paint_line(cx.scene, &label, (tx, snap(ty)));
            if let Some(t) = rec {
                // After the label's last line.
                let last_w = label.width / s;
                let tr = Rect::new(
                    tx + last_w + 8.0,
                    snap(ty + lh - first + (first - (t.height / s + 2.0)) / 2.0),
                    t.width / s + 12.0,
                    t.height / s + 2.0,
                );
                cx.scene
                    .quad(Quad::fill(tr, OPTION_FILL.get()).rounded(4.0));
                cx.text.paint_line(cx.scene, &t, (tr.x + 6.0, tr.y + 1.0));
            }
            if let Some(d) = desc {
                cx.text.paint_line(cx.scene, &d, (tx, snap(ty + lh + 2.0)));
            }
            // Its key, at the right.
            if r < 9 {
                let k = cx
                    .text
                    .shape_line(&(r + 1).to_string(), &[], SUBTLE.get(), &small(), s);
                cx.text.paint_line(
                    cx.scene,
                    &k,
                    (
                        rect.x + rect.w - PAD_X - k.width / s,
                        snap(ty + (first - k.height / s) / 2.0),
                    ),
                );
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseMoved { pos } => {
                let h = self.hit(*pos);
                if h != self.hover {
                    self.hover = h;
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
                let mut f = self.form.borrow_mut();
                match self.hit(*pos) {
                    Some(Hit::Tab(i)) => f.set_page(i),
                    Some(Hit::Row(r)) => {
                        let page = f.page;
                        f.toggle(page, r);
                    }
                    None => {}
                }
                drop(f);
                cx.focus(cx.id());
                cx.set_needs_display();
                cx.set_needs_layout();
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            // Space picks the keyboard's row; 1–9 pick theirs.
            Event::KeyDown(k) => {
                use winit::keyboard::{Key, NamedKey};
                let mut f = self.form.borrow_mut();
                let page = f.page;
                let row = match &k.logical_key {
                    Key::Named(NamedKey::Space) => Some(f.cursor[page]),
                    Key::Character(c) => c
                        .chars()
                        .next()
                        .and_then(|c| c.to_digit(10))
                        .filter(|d| (1..=9).contains(d))
                        .map(|d| d as usize - 1),
                    _ => None,
                };
                let Some(row) = row else {
                    return false;
                };
                if k.state.is_pressed() {
                    f.toggle(page, row);
                    drop(f);
                    cx.set_needs_display();
                    cx.set_needs_layout();
                }
                true
            }
            // A digit typed as text (an input method's commit).
            Event::Ime(winit::event::Ime::Commit(t)) => {
                let Some(d) = t
                    .chars()
                    .next()
                    .and_then(|c| c.to_digit(10))
                    .filter(|d| (1..=9).contains(d))
                else {
                    return false;
                };
                let mut f = self.form.borrow_mut();
                let page = f.page;
                f.toggle(page, d as usize - 1);
                drop(f);
                cx.set_needs_display();
                cx.set_needs_layout();
                true
            }
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                false
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let mut f = self.form.borrow_mut();
        let page = f.page;
        let rows = f.questions[page].rows();
        let a = action;
        if *a == actions::MOVE_DOWN || *a == actions::MOVE_UP {
            if rows > 0 {
                let d = if *a == actions::MOVE_DOWN {
                    1
                } else {
                    rows - 1
                };
                f.cursor[page] = (f.cursor[page] + d) % rows;
            }
        } else if *a == actions::MOVE_LEFT {
            let p = page.saturating_sub(1);
            f.set_page(p);
        } else if *a == actions::MOVE_RIGHT {
            f.set_page(page + 1);
        } else if *a == actions::INSERT_NEWLINE && !f.complete() {
            // Not ready to submit: Enter picks the keyboard's row.
            let row = f.cursor[page];
            f.toggle(page, row);
        } else {
            return false;
        }
        cx.set_needs_display();
        cx.set_needs_layout();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::MOVE_LEFT,
            actions::MOVE_RIGHT,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        let f = self.form.borrow();
        cx.node
            .set_role(if f.questions[f.page].kind == Kind::Multi {
                accesskit::Role::List
            } else {
                accesskit::Role::RadioGroup
            });
        cx.node.set_label(f.questions[f.page].text.clone());
    }

    oxide_ui::impl_as_any!();
}

/// The height of a line of 13 px text (the label's first line).
fn ui_line(scale: f32, text: &mut oxide_render::TextSystem) -> f32 {
    text.shape_line("Ag", &[], STRONG.get(), &ui_style(13.0), scale)
        .height
        / scale
}

/// The card, built in `parent`.
pub(super) struct QuestionCard {
    /// The agent's request.
    pub(super) id: Value,
    pub(super) form: Rc<RefCell<Form>>,
    frame: WidgetId,
    body: WidgetId,
    other_row: WidgetId,
    field: WidgetId,
    pager: WidgetId,
    prev: WidgetId,
    next: WidgetId,
    page_label: WidgetId,
    submit: WidgetId,
    /// What's shown: the version, the field's page.
    shown: Option<(u64, usize)>,
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: oxide_ui::kit::taffy::Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

impl QuestionCard {
    pub(super) fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        id: Value,
        questions: Vec<Question>,
    ) -> Self {
        let n = questions.len();
        let form = Rc::new(RefCell::new(Form::new(questions)));
        let frame = tree.add_child(parent, CardFrame { form: form.clone() });
        let body = tree.add_child(
            frame,
            QuestionBody {
                form: form.clone(),
                published: None,
                hover: None,
                geo: Geo::default(),
                bounds: Rect::default(),
            },
        );
        // "Other"'s field, under the options (indented past the controls).
        let other_row = tree.add_child(
            frame,
            Panel::new(Style {
                // Over the body, in the room it keeps under "Other" (placed
                // by `sync`); a column, the field stretching across it.
                flex_direction: FlexDirection::Column,
                position: oxide_ui::kit::taffy::Position::Absolute,
                inset: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(CARD_PAD + FIELD_INDENT),
                    right: LengthPercentageAuto::length(CARD_PAD),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::auto(),
                },
                ..Default::default()
            }),
        );
        let field = tree.add_child(other_row, TextField::new("Type your answer"));
        tree.set_hidden(other_row, true);
        // Skip, the pager, Submit.
        let actions_row = tree.add_child(
            frame,
            Panel::new(Style {
                justify_content: JustifyContent::FLEX_END,
                ..row(8.0)
            }),
        );
        let skip_form = form.clone();
        tree.add_child(
            actions_row,
            super::FlatButton::new(
                None,
                vec![("Skip".into(), oxide_ui::theme::UI_TEXT_DIM.into())],
                move || {
                    skip_form.borrow_mut().outcome = Some(Outcome::Skip);
                },
            ),
        );
        let pager = tree.add_child(actions_row, Panel::new(row(6.0)));
        let pf = form.clone();
        let prev = tree.add_child(
            pager,
            Button::new("Previous").on_click(move |_| {
                let mut f = pf.borrow_mut();
                let p = f.page.saturating_sub(1);
                f.set_page(p);
            }),
        );
        let page_label = tree.add_child(
            pager,
            Label::new(format!("1 / {n}")).color(SUBTLE).size(12.0),
        );
        let nf = form.clone();
        let next = tree.add_child(
            pager,
            Button::new("Next").on_click(move |_| {
                let mut f = nf.borrow_mut();
                let p = f.page + 1;
                f.set_page(p);
            }),
        );
        tree.set_hidden(pager, n < 2);
        let sf = form.clone();
        let submit = tree.add_child(
            actions_row,
            Button::new("Submit")
                .default_button()
                .on_click(move |_| sf.borrow_mut().submit()),
        );
        let mut card = Self {
            id,
            form,
            frame,
            body,
            other_row,
            field,
            pager,
            prev,
            next,
            page_label,
            submit,
            shown: None,
        };
        card.sync(tree);
        card
    }

    /// The keys' widget, to focus when the card appears.
    pub(super) fn body(&self) -> WidgetId {
        self.body
    }

    /// Each frame: what's typed into the form; "Other"'s field and the
    /// pager as the page needs; Submit while the form is complete. What
    /// the card ended with, once.
    pub(super) fn sync(&mut self, tree: &mut WidgetTree) -> Option<Outcome> {
        let typed = tree
            .get_mut_quiet::<TextField>(self.field)
            .map(|f| f.text().to_string());
        let mut f = self.form.borrow_mut();
        let page = f.page;
        let mut relayout = false;
        // A page change shows its own typed answer.
        if self.shown.is_none_or(|(_, p)| p != page) {
            let text = f.picks[page].text.clone();
            if let Some(t) = tree.get_mut::<TextField>(self.field) {
                t.set_text(text);
            }
            if let Some(l) = tree.get_mut::<Label>(self.page_label) {
                l.set_text(format!("{} / {}", page + 1, f.questions.len()));
            }
        } else if let Some(t) = typed
            && t != f.picks[page].text
        {
            // Typing moves nothing (no new version: the field stays put,
            // and focused); the tabs' checks repaint.
            f.picks[page].text = t;
            let b = tree.frame(self.body);
            tree.invalidate(b);
        }
        if self.shown != Some((f.version, page)) {
            self.shown = Some((f.version, page));
            let b = tree.frame(self.frame);
            tree.invalidate(b);
            relayout = true;
        }
        // The field where the body made room for it, once it has for
        // what's shown (hidden until then: never in the wrong place).
        // (The body leaves no place while the field's hidden, so one
        // laid out before "Other" was picked never counts.)
        let place = f
            .field_y
            .filter(|&(_, p, _)| p == page && f.field_shown(page))
            .map(|(_, _, y)| CARD_PAD + y);
        let top = place.unwrap_or(0.0);
        if tree.is_hidden(self.other_row) != place.is_none() {
            tree.set_hidden(self.other_row, place.is_none());
            relayout = true;
        }
        // As wide as the options past their controls (an absolute box's
        // field would size against the whole card).
        let w = (tree.frame(self.frame).w - 2.0 * CARD_PAD - FIELD_INDENT).max(0.0);
        if let Some(p) = tree.get_mut_quiet::<Panel>(self.other_row)
            && (p.style.inset.top != LengthPercentageAuto::length(top)
                || p.style.size.width != Dimension::length(w))
        {
            p.style.inset.top = LengthPercentageAuto::length(top);
            p.style.size.width = Dimension::length(w);
            relayout = true;
        }
        if place.is_some() && std::mem::take(&mut f.focus_other) {
            tree.set_focus(Some(self.field));
        }
        // Submit once complete; Previous and Next where there's a page.
        let n = f.questions.len();
        for (b, on) in [
            (self.submit, f.complete()),
            (self.prev, page > 0),
            (self.next, page + 1 < n),
        ] {
            if tree
                .get_mut_quiet::<Button>(b)
                .is_some_and(|x| x.is_enabled() != on)
                && let Some(x) = tree.get_mut::<Button>(b)
            {
                x.set_enabled(on);
            }
        }
        let _ = self.pager;
        if relayout {
            tree.set_needs_layout();
        }
        f.outcome.take()
    }

    pub(super) fn remove(self, tree: &mut WidgetTree) {
        let f = tree.frame(self.frame);
        tree.remove(self.frame);
        tree.invalidate(f);
        tree.set_needs_layout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_acp::ElicitOption;

    fn opt(v: &str, d: Option<&str>) -> ElicitOption {
        ElicitOption {
            value: v.into(),
            title: v.into(),
            description: d.map(str::to_string),
        }
    }

    /// The Claude Code adapter's form: a single and a multi-select
    /// question, each with its "Other".
    fn fields() -> Vec<ElicitField> {
        let f = |key: &str, title: Option<&str>, desc: Option<&str>, kind| ElicitField {
            key: key.into(),
            title: title.map(str::to_string),
            description: desc.map(str::to_string),
            kind,
            required: false,
        };
        vec![
            f(
                "question_0",
                Some("Layout"),
                Some("Which layout?"),
                FieldKind::Choice {
                    options: vec![opt("List (Recommended)", None), opt("Grid", Some("Denser"))],
                    multi: false,
                },
            ),
            f("question_0_custom", Some("Other"), None, FieldKind::Text),
            f(
                "question_1",
                Some("Checks"),
                Some("Which checks?"),
                FieldKind::Choice {
                    options: vec![opt("Disk", None), opt("GPU temps", None)],
                    multi: true,
                },
            ),
            f("question_1_custom", Some("Other"), None, FieldKind::Text),
        ]
    }

    #[test]
    fn a_form_becomes_questions_and_answers() {
        let qs = questions("Please answer the following questions.", &fields());
        assert_eq!(qs.len(), 2);
        assert_eq!(
            (qs[0].text.as_str(), qs[0].tab()),
            ("Which layout?", "Layout")
        );
        assert_eq!(qs[0].other.as_deref(), Some("question_0_custom"));
        assert!(qs[0].options[0].recommended && qs[0].options[0].label == "List");
        assert_eq!(qs[0].rows(), 3, "two options and Other");
        let mut f = Form::new(qs);
        assert!(!f.complete());
        f.toggle(0, 0);
        f.toggle(0, 1);
        assert_eq!(f.picks[0].picked, [1], "a radio's alone");
        // Several checks, and Other with text.
        f.toggle(1, 0);
        f.toggle(1, 1);
        f.toggle(1, 2);
        assert!(f.focus_other);
        assert!(!f.complete(), "Other is empty");
        f.picks[1].text = "Fans, \"loud\" ".into();
        assert!(f.complete());
        let c = f.content();
        assert_eq!(c["question_0"], json!("Grid"));
        assert!(!c.contains_key("question_0_custom"));
        assert_eq!(c["question_1"], json!(["Disk", "GPU temps"]));
        assert_eq!(c["question_1_custom"], json!("Fans, \"loud\""));
        assert_eq!(f.summary(), "Grid; Disk, GPU temps, Fans, \"loud\"");
        // Other on a single choice replaces the pick.
        f.toggle(0, 2);
        f.picks[0].text = "Cards".into();
        let c = f.content();
        assert!(!c.contains_key("question_0"));
        assert_eq!(c["question_0_custom"], json!("Cards"));
    }

    /// One question takes the form's message as its text; a lone text
    /// field is a typed question; yes/no is a choice of booleans.
    #[test]
    fn other_kinds_of_fields() {
        let qs = questions(
            "Which database?",
            &[ElicitField {
                key: "question_0".into(),
                title: None,
                description: None,
                kind: FieldKind::Choice {
                    options: vec![opt("Postgres", None)],
                    multi: false,
                },
                required: false,
            }],
        );
        assert_eq!(qs[0].text, "Which database?");
        let qs = questions(
            "Fill in",
            &[
                ElicitField {
                    key: "name".into(),
                    title: Some("Name".into()),
                    description: None,
                    kind: FieldKind::Text,
                    required: true,
                },
                ElicitField {
                    key: "ok".into(),
                    title: Some("Proceed?".into()),
                    description: None,
                    kind: FieldKind::Bool,
                    required: false,
                },
            ],
        );
        assert_eq!(qs[0].kind, Kind::Text { number: false });
        assert_eq!(qs[0].rows(), 0);
        let mut f = Form::new(qs);
        f.picks[0].text = "x".into();
        f.toggle(1, 1);
        assert_eq!(
            f.content(),
            json!({"name": "x", "ok": false})
                .as_object()
                .unwrap()
                .clone()
        );
    }
}

#[cfg(test)]
mod card_tests {
    use super::*;

    /// "Other" picked: its field shows, takes the focus, and what's typed
    /// completes the answer; Previous and Next only where there's a page.
    #[test]
    fn other_shows_its_field() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let qs = questions("", &tests_fields());
        let mut card = QuestionCard::build(&mut tree, root, json!(1), qs);
        assert!(tree.is_hidden(card.other_row));
        let enabled =
            |tree: &mut WidgetTree, b| tree.get_mut_quiet::<Button>(b).unwrap().is_enabled();
        assert!(!enabled(&mut tree, card.prev) && enabled(&mut tree, card.next));
        card.form.borrow_mut().toggle(0, 2);
        assert_eq!(card.sync(&mut tree), None);
        assert!(
            tree.is_hidden(card.other_row),
            "not until the body made room"
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 700.0), 1.0, &mut text);
        card.sync(&mut tree);
        tree.layout((900.0, 700.0), 1.0, &mut text);
        assert!(!tree.is_hidden(card.other_row), "Other's field shown");
        // Under the Other row, inside the card.
        let (field, body) = (tree.frame(card.field), tree.frame(card.body));
        assert!(
            field.y > body.y && field.y + field.h <= body.y + body.h,
            "{field:?} in {body:?}"
        );
        assert_eq!(tree.focused(), Some(card.field));
        // Typed (as an input method commits it).
        tree.key_event(&Event::Ime(winit::event::Ime::Commit("Cards".into())));
        card.sync(&mut tree);
        assert_eq!(card.form.borrow().picks[0].text, "Cards");
        tree.layout((900.0, 700.0), 1.0, &mut text);
        card.sync(&mut tree);
        assert!(
            !tree.is_hidden(card.other_row) && tree.focused() == Some(card.field),
            "typing keeps it"
        );
    }

    fn tests_fields() -> Vec<ElicitField> {
        let opt = |v: &str| oxide_acp::ElicitOption {
            value: v.into(),
            title: v.into(),
            description: None,
        };
        vec![
            ElicitField {
                key: "question_0".into(),
                title: Some("Layout".into()),
                description: Some("Which layout?".into()),
                kind: FieldKind::Choice {
                    options: vec![opt("List"), opt("Grid")],
                    multi: false,
                },
                required: false,
            },
            ElicitField {
                key: "question_0_custom".into(),
                title: Some("Other".into()),
                description: None,
                kind: FieldKind::Text,
                required: false,
            },
            ElicitField {
                key: "question_1".into(),
                title: Some("Size".into()),
                description: Some("How big?".into()),
                kind: FieldKind::Choice {
                    options: vec![opt("S"), opt("L")],
                    multi: false,
                },
                required: false,
            },
        ]
    }
}

// --- A phone's view and answers (ADR 0026) ---------------------------------

impl Question {
    /// As a phone shows it: what the card shows, each text within the
    /// protocol's limits. A choice is answered by its options' labels;
    /// "Other" is typed as a value that isn't one of them.
    pub(super) fn remote(&self) -> oxide_companion_proto::msg::Field {
        use super::remote::cut;
        use oxide_companion_proto::msg::{ChoiceOption, Field, FieldKind as Remote, MAX_TITLE};
        Field {
            id: self.key.clone(),
            label: cut(&self.text, MAX_TITLE),
            header: self
                .header
                .as_deref()
                .filter(|h| !h.trim().is_empty() && *h != self.text)
                .map(|h| cut(h, MAX_TITLE)),
            kind: match self.kind {
                Kind::Text { number } => Remote::Text {
                    multiline: !number,
                    number,
                },
                Kind::Single | Kind::Multi => Remote::Choice {
                    options: self
                        .options
                        .iter()
                        .map(|o| ChoiceOption {
                            label: cut(&o.label, MAX_TITLE),
                            description: o
                                .description
                                .as_deref()
                                .filter(|d| !d.trim().is_empty())
                                .map(|d| cut(d, MAX_TITLE)),
                            recommended: o.recommended,
                        })
                        .collect(),
                    multiple: self.kind == Kind::Multi,
                    other: self.other.is_some(),
                },
            },
        }
    }
}

/// A phone's answers to a form: its content and the log's line, as the
/// card would have made them, or why they don't answer it.
pub(super) fn remote_answer(
    questions: &[Question],
    answers: &[oxide_companion_proto::act::FieldAnswer],
) -> Result<(Map<String, Value>, String), String> {
    use oxide_companion_proto::msg::MAX_TITLE;
    let mut form = Form::new(questions.to_vec());
    for (qi, q) in questions.iter().enumerate() {
        let Some(a) = answers.iter().find(|a| a.field == q.key) else {
            return Err(format!("“{}” isn't answered", q.text));
        };
        let p = &mut form.picks[qi];
        match q.kind {
            Kind::Text { .. } => {
                p.text = a.values.first().cloned().unwrap_or_default();
            }
            Kind::Single | Kind::Multi => {
                for v in &a.values {
                    // By the label the phone was shown (cut to fit).
                    let shown = |o: &Opt| super::remote::cut(&o.label, MAX_TITLE) == *v;
                    match q.options.iter().position(shown) {
                        Some(r) if !p.picked.contains(&r) => p.picked.push(r),
                        Some(_) => {}
                        None if q.other.is_some() && !p.other => {
                            p.other = true;
                            p.text = v.clone();
                        }
                        None => return Err(format!("“{v}” isn't a choice")),
                    }
                }
                if q.kind == Kind::Single && p.picked.len() + usize::from(p.other) > 1 {
                    return Err(format!("“{}” takes one answer", q.text));
                }
            }
        }
        if !form.answered(qi) {
            return Err(format!("“{}” isn't answered", q.text));
        }
    }
    if answers
        .iter()
        .any(|a| !questions.iter().any(|q| q.key == a.field))
    {
        return Err("an answer to no question".into());
    }
    Ok((form.content(), form.summary()))
}

#[cfg(test)]
mod remote_tests {
    use super::*;
    use oxide_companion_proto::act::FieldAnswer;
    use oxide_companion_proto::msg::{FieldKind as Remote, MAX_TITLE};

    fn field(key: &str, title: &str, text: Option<&str>, kind: FieldKind) -> ElicitField {
        ElicitField {
            key: key.into(),
            title: Some(title.into()),
            description: text.map(Into::into),
            kind,
            required: false,
        }
    }

    fn form() -> Vec<Question> {
        let opt = |v: &str, d: Option<&str>| oxide_acp::ElicitOption {
            value: v.into(),
            title: v.into(),
            description: d.map(Into::into),
        };
        questions(
            "",
            &[
                field(
                    "q0",
                    "Layout",
                    Some("Which layout?"),
                    FieldKind::Choice {
                        options: vec![
                            opt("List (Recommended)", Some("One per line")),
                            opt("Grid", Some(" ")),
                        ],
                        multi: false,
                    },
                ),
                field("q0_custom", "Other", None, FieldKind::Text),
                field(
                    "q1",
                    "Size",
                    None,
                    FieldKind::Choice {
                        options: vec![opt(&"x".repeat(MAX_TITLE + 9), None)],
                        multi: true,
                    },
                ),
                field("q2", "How many?", None, FieldKind::Number),
            ],
        )
    }

    fn answer(field: &str, values: &[&str]) -> FieldAnswer {
        FieldAnswer {
            field: field.into(),
            values: values.iter().map(|v| v.to_string()).collect(),
        }
    }

    /// A phone gets all the card shows: the header, each option's
    /// description and "Recommended", whether "Other" is taken, and that
    /// a number is wanted.
    #[test]
    fn a_phone_is_given_all_the_card_shows() {
        let qs = form();
        let layout = qs[0].remote();
        assert_eq!(layout.label, "Which layout?");
        assert_eq!(layout.header.as_deref(), Some("Layout"));
        let Remote::Choice {
            options,
            multiple: false,
            other: true,
        } = layout.kind
        else {
            panic!("{:?}", layout.kind)
        };
        assert_eq!(options[0].label, "List");
        assert!(options[0].recommended && !options[1].recommended);
        assert_eq!(options[0].description.as_deref(), Some("One per line"));
        assert_eq!(options[1].description, None, "a blank one isn't shown");

        let size = qs[1].remote();
        assert_eq!(size.header, None, "the question's own text, not repeated");
        let Remote::Choice {
            options,
            multiple: true,
            other: false,
        } = size.kind
        else {
            panic!("{:?}", size.kind)
        };
        assert_eq!(options[0].label.len(), MAX_TITLE);
        assert_eq!(
            qs[2].remote().kind,
            Remote::Text {
                multiline: false,
                number: true
            }
        );
    }

    /// Its answers make the form's content: options by the labels it was
    /// shown (a long one's cut), anything else as "Other" where the
    /// question takes one.
    #[test]
    fn a_phones_answers_fill_the_form() {
        let qs = form();
        let long = "x".repeat(MAX_TITLE);
        let (content, summary) = remote_answer(
            &qs,
            &[
                answer("q0", &["Cards"]),
                answer("q1", &[&long]),
                answer("q2", &["12"]),
            ],
        )
        .unwrap();
        assert_eq!(content["q0_custom"], json!("Cards"));
        assert!(!content.contains_key("q0"));
        assert_eq!(content["q1"], json!(["x".repeat(MAX_TITLE + 9)]));
        assert_eq!(content["q2"], json!(12.0));
        assert!(summary.starts_with("Cards; "));

        let refused = |q0: &[&str], q1: &str, q2: &str| {
            remote_answer(
                &qs,
                &[answer("q0", q0), answer("q1", &[q1]), answer("q2", &[q2])],
            )
            .unwrap_err()
        };
        assert!(refused(&["List", "Cards"], &long, "1").contains("takes one answer"));
        assert!(refused(&["List"], "other", "1").contains("isn't a choice"));
        assert!(refused(&["List"], &long, "many").contains("isn't answered"));
    }
}
