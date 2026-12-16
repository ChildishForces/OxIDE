//! What the pairing dialog shows (ADR 0026): the QR code with its time
//! left, the steps, what the phone may do, the six-digit code to compare,
//! and how it ended. `companion.rs` says which of these shows when; every
//! step with a code has the same two columns, so one becomes the next in
//! place.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_companion::PairingClosed;
use oxide_companion::proto::msg::Scopes;
use oxide_render::{Frame, Icon, Quad, Rect, Surface};
use oxide_ui::kit::taffy::{AlignItems, Dimension, JustifyContent, Size, Style};
use oxide_ui::kit::widgets::{Label, Panel, ProgressBar, Prose, Toggle, ui_style};
use oxide_ui::kit::{AccessCx, DrawCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme::{self, Paint};

use crate::mcp_pages::{column, row};

/// How long a code is good for.
pub const VALID: Duration = Duration::from_secs(oxide_companion::proto::pairing::VALIDITY_SECS);

/// A scope's switch: its flag in [`Scopes`].
pub type ScopeField = fn(&mut Scopes) -> &mut bool;
/// What the phone may do, chosen beside the QR code or the code to
/// compare: one choice for the whole pairing.
pub type Chosen = Rc<RefCell<Scopes>>;

/// The QR code's and the six digits' column, and the one beside it.
const LEFT: f32 = 232.0;
const RIGHT: f32 = 372.0;
/// The steps without a code.
const NARROW: f32 = 400.0;

fn wide(style: Style, w: f32) -> Style {
    Style {
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::auto(),
        },
        ..style
    }
}

/// The two columns of a step with a code.
fn columns(tree: &mut WidgetTree, body: WidgetId) -> (WidgetId, WidgetId) {
    let both = tree.add_child(
        body,
        Panel::new(Style {
            align_items: AlignItems::FLEX_START,
            ..row(28.0)
        }),
    );
    let left = tree.add_child(both, Panel::new(wide(column(12.0), LEFT)));
    let right = tree.add_child(both, Panel::new(wide(column(16.0), RIGHT)));
    (left, right)
}

/// A step's heading and the text under it, wrapped to `w`.
fn heading(tree: &mut WidgetTree, parent: WidgetId, w: f32, title: &str, text: &str) {
    let col = tree.add_child(parent, Panel::new(wide(column(6.0), w)));
    tree.add_child(
        col,
        Label::new(title).size(18.0).bold().color(theme::UI_TEXT),
    );
    tree.add_child(
        col,
        Prose::plain(text)
            .color(theme::UI_TEXT_SECONDARY)
            .max_width(w),
    );
}

/// The QR code to scan, or, once the pairing ended, the code faded and
/// why: the steps, and what the phone may do.
pub fn scan(
    tree: &mut WidgetTree,
    body: WidgetId,
    text: &str,
    ended: Option<PairingClosed>,
    until: Instant,
    chosen: &Chosen,
) {
    let (left, right) = columns(tree, body);
    tree.add_child(left, QrCode::new(text, ended.is_some()));
    match ended {
        None => {
            tree.add_child(left, TimeLeft { until });
        }
        Some(why) => {
            let line = tree.add_child(
                left,
                Panel::new(Style {
                    justify_content: JustifyContent::CENTER,
                    ..row(0.0)
                }),
            );
            tree.add_child(line, Label::new(closed_text(why)).color(theme::WARNING));
        }
    }
    let top = tree.add_child(right, Panel::new(column(10.0)));
    tree.add_child(
        top,
        Label::new("Scan with your phone")
            .size(18.0)
            .bold()
            .color(theme::UI_TEXT),
    );
    for (i, step) in [
        "Open the OxIDE app on your phone, on the same network or VPN as this computer.",
        "Point its camera at this code.",
        "Check that both show the same six digits, then click Pair here.",
    ]
    .into_iter()
    .enumerate()
    {
        let line = tree.add_child(
            top,
            Panel::new(Style {
                align_items: AlignItems::FLEX_START,
                ..row(10.0)
            }),
        );
        tree.add_child(line, StepNumber(i + 1));
        tree.add_child(
            line,
            Prose::plain(step)
                .color(theme::UI_TEXT)
                .max_width(RIGHT - STEP - 10.0),
        );
    }
    permissions(tree, right, chosen);
}

/// The six digits to compare with the phone's.
pub fn compare(tree: &mut WidgetTree, body: WidgetId, name: &str, code: &str, chosen: &Chosen) {
    let (left, right) = columns(tree, body);
    let card = tree.add_child(
        left,
        Panel::new(Style {
            align_items: AlignItems::CENTER,
            justify_content: JustifyContent::CENTER,
            size: Size {
                width: Dimension::length(LEFT),
                height: Dimension::length(LEFT),
            },
            ..column(16.0)
        })
        .background(theme::CARD)
        .border(1.0, theme::BORDER)
        .rounded(RADIUS),
    );
    tree.add_child(
        card,
        Label::new("Your phone should show").color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(card, Digits(code.to_string()));
    heading(
        tree,
        right,
        RIGHT,
        &format!("Pair “{name}”?"),
        "Check that your phone shows the same code. If it doesn't, someone else scanned the code: don't pair.",
    );
    permissions(tree, right, chosen);
}

/// What this phone may do, each its own switch.
fn permissions(tree: &mut WidgetTree, parent: WidgetId, chosen: &Chosen) {
    let col = tree.add_child(
        parent,
        Panel::new(column(4.0)).labeled("What this phone may do"),
    );
    tree.add_child(
        col,
        Label::new("What this phone may do:").color(theme::UI_TEXT_SECONDARY),
    );
    let switches: [(&str, ScopeField); 5] = [
        ("See sessions and their transcripts", |s| &mut s.watch),
        ("Answer questions and permission requests", |s| {
            &mut s.answer
        }),
        (
            "Send prompts, stop, choose the model, start sessions",
            |s| &mut s.prompt,
        ),
        ("Switch modes (never to one that skips approvals)", |s| {
            &mut s.modes
        }),
        ("Answer “Allow Always”", |s| &mut s.always),
    ];
    for (title, field) in switches {
        let on = *field(&mut chosen.borrow_mut());
        let chosen = chosen.clone();
        tree.add_child(
            col,
            Toggle::new(title, on).on_change(move |_, v| *field(&mut chosen.borrow_mut()) = v),
        );
    }
}

/// A step without a code: an icon, a title and what it says.
pub fn message(tree: &mut WidgetTree, body: WidgetId, icon: Badge, title: &str, text: &str) {
    let line = tree.add_child(
        body,
        Panel::new(wide(
            Style {
                align_items: AlignItems::FLEX_START,
                ..row(16.0)
            },
            NARROW,
        )),
    );
    tree.add_child(line, icon);
    heading(tree, line, NARROW - BADGE - 16.0, title, text);
}

/// Starting to listen.
pub fn starting(tree: &mut WidgetTree, body: WidgetId) {
    let col = tree.add_child(body, Panel::new(wide(column(14.0), NARROW)));
    tree.add_child(
        col,
        Label::new("Starting to listen for phones…").color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(col, ProgressBar::indeterminate().width(NARROW));
}

pub fn closed_text(why: PairingClosed) -> &'static str {
    match why {
        PairingClosed::Expired => "This code expired",
        PairingClosed::TooManyAttempts => "Stopped: three wrong attempts",
        PairingClosed::PhoneLeft => "The phone left before pairing",
    }
}

// --- Its widgets -------------------------------------------------------------

/// An icon in a tinted circle.
pub struct Badge {
    icon: &'static Icon,
    color: Paint,
}

/// A badge's circle and its icon, logical px.
const BADGE: f32 = 44.0;
const BADGE_ICON: f32 = 22.0;

impl Badge {
    pub fn new(icon: &'static Icon, color: impl Into<Paint>) -> Self {
        Self {
            icon,
            color: color.into(),
        }
    }
}

impl Widget for Badge {
    fn style(&self) -> Style {
        fixed(BADGE, BADGE)
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (BADGE, BADGE)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let mut tint = self.color.get();
        tint.a *= 0.16;
        cx.scene.quad(Quad::fill(b, tint).rounded(BADGE / 2.0));
        let inset = (BADGE - BADGE_ICON) / 2.0;
        cx.text.paint_icon(
            cx.scene,
            self.icon,
            (b.x + inset, b.y + inset),
            BADGE_ICON,
            1.0,
        );
    }

    /// Decoration: the title beside it says it.
    fn accessibility(&mut self, _cx: &mut AccessCx) {}

    oxide_ui::impl_as_any!();
}

fn fixed(w: f32, h: f32) -> Style {
    Style {
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::length(h),
        },
        ..Default::default()
    }
}

/// `text` centered in `r`.
fn centered(cx: &mut DrawCx, r: Rect, text: &str, color: Paint, size: f32, mono: bool) {
    let mut style = ui_style(size);
    if mono {
        style.family = theme::MONO_FONT.into();
    }
    style.weight = 600.0;
    let s = cx.scale;
    let line = cx.text.shape_line(text, &[], color.get(), &style, s);
    let at = (
        r.x + (r.w - line.width / s) / 2.0,
        r.y + (r.h - line.height / s) / 2.0,
    );
    cx.text.paint_line(cx.scene, &line, at);
}

/// A step's number in a circle.
struct StepNumber(usize);

const STEP: f32 = 20.0;

impl Widget for StepNumber {
    fn style(&self) -> Style {
        fixed(STEP, STEP)
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (STEP, STEP)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene
            .quad(Quad::fill(b, theme::FILL_STRONG.get()).rounded(STEP / 2.0));
        let n = self.0.to_string();
        centered(cx, b, &n, theme::UI_TEXT.into(), 11.0, false);
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_value(format!("{}.", self.0));
    }

    oxide_ui::impl_as_any!();
}

/// The six digits, each in a box, in two groups of three.
struct Digits(String);

const DIGIT: (f32, f32) = (28.0, 40.0);
const DIGIT_GAP: f32 = 4.0;
const GROUP_GAP: f32 = 12.0;

impl Digits {
    fn size(&self) -> (f32, f32) {
        let groups = self.0.split(' ').count() as f32;
        let digits = self.0.chars().filter(|c| *c != ' ').count() as f32;
        (
            digits * DIGIT.0 + (digits - groups) * DIGIT_GAP + (groups - 1.0) * GROUP_GAP,
            DIGIT.1,
        )
    }
}

impl Widget for Digits {
    fn style(&self) -> Style {
        let (w, h) = self.size();
        fixed(w, h)
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        self.size()
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let mut x = b.x;
        for group in self.0.split(' ') {
            for c in group.chars() {
                let r = Rect::new(x, b.y, DIGIT.0, DIGIT.1);
                cx.scene.quad(
                    Quad::fill(r, theme::FIELD.get())
                        .rounded(6.0)
                        .border(1.0, theme::CONTROL_BORDER.get()),
                );
                let c = c.to_string();
                centered(cx, r, &c, theme::UI_TEXT.into(), 22.0, true);
                x += DIGIT.0 + DIGIT_GAP;
            }
            x += GROUP_GAP - DIGIT_GAP;
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        cx.node.set_label("Pairing code");
        // Read digit by digit, not as a number.
        let spaced: Vec<String> = self
            .0
            .chars()
            .filter(|c| *c != ' ')
            .map(String::from)
            .collect();
        cx.node.set_value(spaced.join(" "));
    }

    oxide_ui::impl_as_any!();
}

/// How long the code is still good: the time, and a bar that empties.
/// Redrawn once a second.
struct TimeLeft {
    until: Instant,
}

const TIME_H: f32 = 26.0;
const BAR_H: f32 = 4.0;

/// `left` as `1:43`, whole seconds rounded up.
fn clock(left: Duration) -> String {
    let s = left.as_millis().div_ceil(1000);
    format!("{}:{:02}", s / 60, s % 60)
}

impl Widget for TimeLeft {
    fn style(&self) -> Style {
        fixed(LEFT, TIME_H)
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (LEFT, TIME_H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let now = Instant::now();
        let left = self.until.saturating_duration_since(now);
        let part = (left.as_secs_f32() / VALID.as_secs_f32()).clamp(0.0, 1.0);
        let bar = Rect::new(b.x, b.y, b.w, BAR_H);
        cx.scene
            .quad(Quad::fill(bar, theme::FILL_STRONG.get()).rounded(BAR_H / 2.0));
        if part > 0.0 {
            let full = Rect::new(b.x, b.y, (b.w * part).max(BAR_H), BAR_H);
            cx.scene
                .quad(Quad::fill(full, theme::CHECKED.get()).rounded(BAR_H / 2.0));
        }
        let s = cx.scale;
        let text = format!("Expires in {}", clock(left));
        let line = cx.text.shape_line(
            &text,
            &[],
            theme::UI_TEXT_SECONDARY.get(),
            &ui_style(12.0),
            s,
        );
        let at = (
            b.x + (b.w - line.width / s) / 2.0,
            b.y + b.h - line.height / s,
        );
        cx.text.paint_line(cx.scene, &line, at);
        if !left.is_zero() {
            // When the whole seconds next change.
            let part = Duration::from_nanos(u64::from(left.subsec_nanos()));
            let wait = if part.is_zero() {
                Duration::from_secs(1)
            } else {
                part
            };
            cx.set_needs_display_in_at(b, now + wait);
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Label);
        // Not the seconds: they'd be read out again and again.
        cx.node
            .set_value("The code is good for two minutes and one phone");
    }

    oxide_ui::impl_as_any!();
}

/// A QR code drawn from its modules: dark on white whatever the theme
/// (a scanner needs that contrast), with its quiet zone; faded once it's
/// no longer good.
pub struct QrCode {
    surface: Surface,
    frame: Option<Frame>,
    ended: bool,
}

const RADIUS: f32 = 12.0;

impl QrCode {
    fn new(text: &str, ended: bool) -> Self {
        Self {
            surface: Surface::new(),
            frame: qr_frame(text),
            ended,
        }
    }
}

/// The code as pixels: each module 8 px, four modules of quiet zone.
pub fn qr_frame(text: &str) -> Option<Frame> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).ok()?;
    let n = code.width();
    let colors = code.to_colors();
    let (quiet, scale) = (4usize, 8usize);
    let side = (n + 2 * quiet) * scale;
    let mut px = vec![255u8; side * side * 4];
    for y in 0..n {
        for x in 0..n {
            if colors[y * n + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    let row = ((y + quiet) * scale + dy) * side;
                    for dx in 0..scale {
                        let i = (row + (x + quiet) * scale + dx) * 4;
                        px[i..i + 3].copy_from_slice(&[0, 0, 0]);
                    }
                }
            }
        }
    }
    Some(Frame {
        width: side as u32,
        height: side as u32,
        pixels: px.into(),
        dirty: None,
    })
}

impl Widget for QrCode {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            align_self: Some(oxide_ui::kit::taffy::AlignItems::CENTER),
            size: Size {
                width: Dimension::length(LEFT),
                height: Dimension::length(LEFT),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        (LEFT, LEFT)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        if let Some(f) = self.frame.take() {
            self.surface.set_frame(f);
        }
        let opacity = if self.ended { 0.15 } else { 1.0 };
        cx.scene
            .surface(self.surface.id(), cx.bounds(), opacity, RADIUS);
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        // Its text isn't given: it's a secret, only for the phone's camera.
        cx.node.set_label(if self.ended {
            "Pairing code, no longer good"
        } else {
            "Pairing code: scan it with the OxIDE app on your phone"
        });
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qr_code_is_dark_modules_on_white_with_a_quiet_zone() {
        let f = qr_frame("oxide-companion:pair?v=1").unwrap();
        assert_eq!(f.width, f.height);
        // The corner (quiet zone) is white; the finder pattern's first
        // module, just inside it, is dark.
        assert_eq!(&f.pixels[..4], &[255, 255, 255, 255]);
        let side = f.width as usize;
        let at = ((4 * 8) * side + 4 * 8) * 4;
        assert_eq!(&f.pixels[at..at + 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn the_time_left_rounds_up_to_whole_seconds() {
        assert_eq!(clock(Duration::from_secs(120)), "2:00");
        assert_eq!(clock(Duration::from_millis(59_001)), "1:00");
        assert_eq!(clock(Duration::from_millis(9_000)), "0:09");
        assert_eq!(clock(Duration::ZERO), "0:00");
    }

    /// A permission changed beside the QR code is the one shown, and
    /// given, when the phone asks.
    #[test]
    fn permissions_chosen_while_scanning_carry_to_the_question() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(column(0.0)));
        tree.set_root(root);
        let chosen: Chosen = Rc::new(RefCell::new(Scopes::DEFAULT));
        let switches = |tree: &mut WidgetTree, root: WidgetId| {
            let mut found = Vec::new();
            let mut stack = vec![root];
            while let Some(id) = stack.pop() {
                if tree.get_mut_quiet::<Toggle>(id).is_some() {
                    found.push(id);
                }
                stack.extend(tree.children(id).iter().rev());
            }
            found
        };
        scan(&mut tree, root, "x", None, Instant::now(), &chosen);
        let all = switches(&mut tree, root);
        assert_eq!(all.len(), 5);
        // Prompt, on at first, off; Modes, off at first, on.
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        for i in [2, 3] {
            let f = tree.frame(all[i]);
            let at = (f.x + 5.0, f.y + f.h / 2.0);
            tree.mouse_down(at, winit::event::MouseButton::Left, 1);
            tree.mouse_up(at, winit::event::MouseButton::Left);
        }
        assert!(!chosen.borrow().prompt && chosen.borrow().modes);
        for c in tree.children(root).to_vec() {
            tree.remove(c);
        }
        compare(&mut tree, root, "Phone", "123 456", &chosen);
        let on: Vec<bool> = switches(&mut tree, root)
            .into_iter()
            .map(|id| tree.get_mut_quiet::<Toggle>(id).unwrap().is_on())
            .collect();
        assert_eq!(on, [true, true, false, true, false]);
    }
}
