//! A push button (`NSButton`). Click, Space or Enter fires `on_click`; from
//! the keyboard or accessibility it's drawn pressed for a moment too.
//!
//! Variants, which combine freely (D-421):
//! - **plain** or **default** (`default_button`: blue, a dialog's OK);
//! - **outlined** (`outlined`): a 1 px `POPUP_BORDER` outline rounded
//!   5 px, `UI_TEXT`, no fill, unchanged by hover and press (D-420);
//! - **glass** (`glass`, D-1798329864): frosted glass, in place of a
//!   fill or an outline. What's under it shows through, blurred, and its
//!   edge takes the colours around it (within `GLASS_REACH`); no
//!   refraction. Hovered, the light runs along its rim; pressed, the rim
//!   lights up, it grows a little, and its tint lightens (dark themes) or
//!   darkens (light ones), each eased. For a control over content: a
//!   picture, a canvas, a document. The default one's tint is the default
//!   button's blue. A capsule, or with 6 px corners
//!   (`glass_shaped(GlassShape::Rounded)`);
//! - **split** (`menu`): past a thin divider, a ▾ that opens a menu of
//!   alternatives (New Session, D-392). A press on the ▾ calls the menu
//!   callback at once (the owner shows the menu under the frame); the
//!   action still fires on release. ↓ opens the menu from the keyboard;
//! - **sizes** (`size`): `Regular`, the dialog button (14 px sides, at
//!   least 72 px wide), or `Compact`, a toolbar's (8 px sides, as wide as
//!   its content; 12 px sides on a glass capsule, clear of its round ends). Both
//!   are 28 px tall.
//!
//! **Loading** (`set_loading`, D-573): its content fades out and a spinner
//! fades in at its centre; it keeps its size, its colours at rest and any
//! focus it had, but can't be pressed or focused (no press, hover, click,
//! keys or menu) until it's done.

use std::time::{Duration, Instant};

use oxide_render::{Color, Glass, Icon, Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::keyboard::{Key, NamedKey};

use super::basic::{Callback, ui_style};
use crate::kit::focus::FOCUSED_WIDTH;
use crate::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, MouseButton, Widget};
use crate::theme;

const H: f32 = 28.0;
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 6.0;
/// The ▾ part: its width (the divider at its left edge) and icon.
const MENU_W: f32 = 24.0;
const CHEVRON: f32 = 12.0;
/// A loading button's spinner.
const SPINNER: f32 = 14.0;
/// Glass: how far around it its edge takes colours from, how far what's
/// under it is blurred, and how much of the default's blue covers that.
const GLASS_REACH: f32 = 20.0;
const GLASS_BLUR: f32 = 8.0;
const GLASS_DEFAULT_ALPHA: f32 = 0.9;
/// How far its light goes round when hovered, and further when pressed
/// (radians), how lit up its rim is when hovered (pressed: fully), and the
/// most it grows across when pressed (logical px).
const GLASS_HOVER_TURN: f32 = 0.7;
const GLASS_PRESS_TURN: f32 = 0.5;
const GLASS_HOVER_SHINE: f32 = 0.35;
const GLASS_MAX_GROW: f32 = 4.0;
/// Rounded glass's corners: a little rounder than a filled button's, as
/// its rim makes them look tighter.
const GLASS_RADIUS: f32 = 6.0;

/// A state coming on (1) or going (0), eased, turning back from wherever
/// it had got to.
#[derive(Default)]
struct Ease {
    on: bool,
    from: f32,
    since: Option<Instant>,
    over: Duration,
}

impl Ease {
    fn set(&mut self, on: bool, over: Duration) {
        if on != self.on {
            self.from = self.progress();
            self.on = on;
            self.over = over;
            self.since = Some(Instant::now());
        }
    }

    /// How far along its time it is, 1 when it's done.
    fn time(&self) -> f32 {
        let over = theme::motion::duration(self.over).as_secs_f32();
        match self.since {
            Some(since) if over > 0.0 => (since.elapsed().as_secs_f32() / over).min(1.0),
            _ => 1.0,
        }
    }

    fn progress(&self) -> f32 {
        let to = if self.on { 1.0 } else { 0.0 };
        self.from + (to - self.from) * theme::motion::EASE_RESPOND.at(self.time())
    }
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    let m = |a: f32, b: f32| a + (b - a) * k;
    Color::rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

/// A button's size: its side padding and least width (D-421).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    /// A dialog's or form's: 14 px sides, at least 72 px wide.
    #[default]
    Regular,
    /// A toolbar's or panel header's: 8 px sides, as wide as its content.
    Compact,
}

impl ButtonSize {
    fn pad(self) -> f32 {
        match self {
            ButtonSize::Regular => 14.0,
            ButtonSize::Compact => 8.0,
        }
    }

    fn min_width(self) -> f32 {
        match self {
            ButtonSize::Regular => 72.0,
            ButtonSize::Compact => 0.0,
        }
    }
}

/// A glass button's outline (D-1798329864).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassShape {
    /// Round ends, as macOS's and iOS's: for a control floating on its own.
    #[default]
    Capsule,
    /// 6 px corners, near other buttons': among other controls.
    Rounded,
}

pub struct Button {
    title: String,
    pub default: bool,
    /// Drawn as an outline: no fill, no hover or press (D-420).
    outlined: bool,
    /// Drawn as glass; never with `outlined`.
    glass: bool,
    shape: GlassShape,
    /// Glass easing in and out of being hovered and pressed.
    hover: Ease,
    press: Ease,
    size: ButtonSize,
    /// Before the title (16 px), e.g. a dialog's Run and Debug.
    icon: Option<Icon>,
    /// Disabled: dimmed, ignores clicks and keys (`set_enabled`).
    enabled: bool,
    /// In the Tab order (a toolbar's split button isn't).
    focusable: bool,
    on_click: Option<Callback>,
    /// Split: the ▾'s callback and name (accessibility).
    menu: Option<Callback>,
    menu_title: String,
    /// The press began on the action (not the ▾) and is still over it.
    pressed: bool,
    /// A press on the action is being tracked (it may leave and return).
    tracking: bool,
    /// Clicked without the mouse: drawn pressed until then.
    flash: Option<Instant>,
    shaped: Option<(f32, Color, ShapedLine)>,
    /// Its focus border (D-276).
    focus: crate::kit::focus::FocusBorder,
    /// Loading (D-573), and the fade towards it: how far it had got (0 the
    /// content, 1 the spinner) when it last changed, and when.
    loading: bool,
    fade: (f32, Instant),
    /// The spinner's start.
    spin: Instant,
}

impl Button {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: crate::i18n::tr_owned(title.into()),
            default: false,
            outlined: false,
            glass: false,
            shape: GlassShape::Capsule,
            hover: Ease::default(),
            press: Ease::default(),
            size: ButtonSize::Regular,
            icon: None,
            enabled: true,
            focusable: true,
            on_click: None,
            menu: None,
            menu_title: "More".into(),
            pressed: false,
            tracking: false,
            flash: None,
            shaped: None,
            focus: Default::default(),
            loading: false,
            fade: (0.0, Instant::now()),
            spin: Instant::now(),
        }
    }

    /// Loading (D-573): the content fades out, a spinner fades in at the
    /// centre, and it can't be pressed until `set_loading(false)`.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self.fade = (if loading { 1.0 } else { 0.0 }, Instant::now());
        self
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Start or stop loading, fading between the content and the spinner
    /// (from wherever a fade had got to); returns whether it changed
    /// (repaint it: `tree.get_mut` does).
    pub fn set_loading(&mut self, loading: bool) -> bool {
        if loading == self.loading {
            return false;
        }
        let now = Instant::now();
        let at = self.fade_at(now);
        if loading && at <= 0.0 {
            self.spin = now;
        }
        self.loading = loading;
        self.fade = (at, now);
        self.pressed = false;
        self.tracking = false;
        self.flash = None;
        true
    }

    /// The fade's progress at `now`: 0 shows the content, 1 the spinner.
    fn fade_at(&self, now: Instant) -> f32 {
        let (from, since) = self.fade;
        let to = if self.loading { 1.0 } else { 0.0 };
        let d = theme::motion::duration(theme::motion::FADE).as_secs_f32();
        let u = if d <= 0.0 {
            1.0
        } else {
            (now.saturating_duration_since(since).as_secs_f32() / d).min(1.0)
        };
        from + (to - from) * theme::motion::EASE_FADE.at(u)
    }

    /// It takes presses, clicks and keys: enabled and not loading.
    fn live(&self) -> bool {
        self.enabled && !self.loading
    }

    /// An icon before the title.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A new icon, or none (through `tree.get_mut`, which re-measures it).
    pub fn set_icon(&mut self, icon: Option<Icon>) {
        self.icon = icon;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable it; returns whether that changed (repaint it).
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        let changed = enabled != self.enabled;
        self.enabled = enabled;
        if !enabled {
            self.pressed = false;
            self.tracking = false;
            self.flash = None;
        }
        changed
    }

    /// The default button (blue, like a dialog's OK).
    pub fn default_button(mut self) -> Self {
        self.default = true;
        self
    }

    /// Whether it's drawn as the default button.
    pub fn set_default(&mut self, on: bool) {
        self.default = on;
    }

    /// Drawn as an outline: a 1 px `POPUP_BORDER` outline rounded 5 px,
    /// `UI_TEXT`, no fill, unchanged by hover and press (and by
    /// `default_button`, which still makes it the default). Focused, it
    /// shows the focus border; disabled, a dimmed title.
    pub fn outlined(mut self) -> Self {
        self.outlined = true;
        self.glass = false;
        self
    }

    /// Drawn as glass, a capsule (D-1798329864), in place of a fill or an outline
    /// (the last of the two asked for wins). It repaints with anything
    /// that changes within 20 px of it, and costs GPU passes of its own:
    /// for a few controls over content, not a form's every button.
    pub fn glass(mut self) -> Self {
        self.glass = true;
        self.outlined = false;
        self
    }

    /// [`glass`](Self::glass) of this shape: a capsule, or with 6 px
    /// corners.
    pub fn glass_shaped(mut self, shape: GlassShape) -> Self {
        self.shape = shape;
        self.glass()
    }

    fn capsule(&self) -> bool {
        self.glass && self.shape == GlassShape::Capsule
    }

    /// The padding at each side.
    fn pad(&self) -> f32 {
        if self.capsule() {
            self.size.pad().max(12.0)
        } else {
            self.size.pad()
        }
    }

    /// The glass it's drawn as, at `b`: hovered and pressed as far as
    /// those have got.
    fn glass_at(&self, b: Rect) -> Glass {
        let (h, p) = (self.hover.progress(), self.press.progress());
        let (rest, hover, pressed) = if self.default && self.enabled {
            (
                theme::BUTTON_DEFAULT.with_alpha(GLASS_DEFAULT_ALPHA),
                theme::BUTTON_DEFAULT_HOVER.with_alpha(GLASS_DEFAULT_ALPHA),
                theme::GLASS_DEFAULT_PRESSED.with_alpha(GLASS_DEFAULT_ALPHA),
            )
        } else {
            (
                theme::GLASS.get(),
                theme::GLASS_HOVER.get(),
                theme::GLASS_PRESSED.get(),
            )
        };
        Glass {
            bounds: b,
            corner_radius: self.radius(),
            blur: GLASS_BLUR,
            reach: GLASS_REACH,
            tint: mix(mix(rest, hover, h), pressed, p),
            highlight: theme::GLASS_HIGHLIGHT.get(),
            outline: theme::GLASS_OUTLINE.get(),
            strength: if self.enabled { 1.0 } else { 0.4 },
            turn: GLASS_HOVER_TURN * h + GLASS_PRESS_TURN * p,
            shine: GLASS_HOVER_SHINE * h * (1.0 - p) + p,
            // A wide one grows by no more across than a usual one.
            grow: theme::motion::PRESS_GROW.min(GLASS_MAX_GROW / b.w.max(1.0)) * p,
        }
    }

    /// Regular (the default) or Compact.
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// A split button: a ▾ after the title, past a divider, that calls `f`
    /// when pressed (or on ↓ when focused). Show the alternatives under
    /// the button's frame from it.
    pub fn menu(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.menu = Some(Box::new(f));
        self
    }

    /// Make it split (or change its ▾'s menu) after it's built (D-650: a
    /// dialog's Push ▾ Force Push).
    pub fn set_menu(&mut self, f: impl FnMut(&mut EventCx) + 'static) {
        self.menu = Some(Box::new(f));
    }

    /// The ▾'s name to accessibility, e.g. "Choose the agent".
    pub fn menu_titled(mut self, title: impl Into<String>) -> Self {
        self.menu_title = title.into();
        self
    }

    /// Out of the Tab order (a toolbar control).
    pub fn not_focusable(mut self) -> Self {
        self.focusable = false;
        self
    }

    pub fn on_click(mut self, f: impl FnMut(&mut EventCx) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn set_on_click(&mut self, f: impl FnMut(&mut EventCx) + 'static) {
        self.on_click = Some(Box::new(f));
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Through `tree.get_mut` the button is repainted and re-measured.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = crate::i18n::tr_owned(title.into());
        if title != self.title {
            self.title = title;
            self.shaped = None;
        }
    }

    fn click(&mut self, cx: &mut EventCx) {
        if !self.live() {
            return;
        }
        if let Some(f) = &mut self.on_click {
            f(cx);
        }
    }

    /// A click from the keyboard or accessibility: it acts at once, and is
    /// drawn pressed for a moment, as `NSButton`'s `performClick:` does
    /// (a held key's repeats keep it pressed).
    fn key_click(&mut self, cx: &mut EventCx) {
        if self.live() && !self.outlined && !theme::motion::instant() {
            self.flash = Some(Instant::now() + theme::motion::PRESS);
            cx.set_needs_display();
        }
        self.click(cx);
    }

    fn open_menu(&mut self, cx: &mut EventCx) {
        if !self.live() {
            return;
        }
        if let Some(f) = &mut self.menu {
            f(cx);
        }
    }

    /// The ▾ part of `b`, when split.
    fn menu_rect(&self, b: Rect) -> Option<Rect> {
        self.menu
            .is_some()
            .then(|| Rect::new(b.x + b.w - MENU_W, b.y, MENU_W, b.h))
    }

    /// The action's part of `b`: all of it, or what the ▾ leaves.
    fn action_rect(&self, b: Rect) -> Rect {
        match self.menu_rect(b) {
            Some(m) => Rect::new(b.x, b.y, m.x - b.x, b.h),
            None => b,
        }
    }

    fn radius(&self) -> f32 {
        if self.capsule() {
            H / 2.0
        } else if self.glass {
            GLASS_RADIUS
        } else if self.outlined {
            5.0
        } else {
            4.0
        }
    }

    fn text_color(&self) -> Color {
        if !self.enabled {
            theme::TEXT_MUTED
        } else if self.outlined {
            theme::UI_TEXT
        } else if self.default {
            theme::BUTTON_DEFAULT_TEXT
        } else {
            theme::BUTTON_TEXT
        }
        .get()
    }
}

/// A ▾ chevron (8 × 4 px) centred on (`x`, `y`): round quads every 0.25 px
/// along its two strokes, as the renderer has no lines.
fn chevron(cx: &mut DrawCx, x: f32, y: f32, c: Color) {
    const HALF_W: f32 = 3.5;
    const HALF_H: f32 = 1.75;
    const STROKE: f32 = 1.25;
    let n = 16;
    for k in 0..=n {
        let u = k as f32 / n as f32;
        let dy = -HALF_H + 2.0 * HALF_H * u;
        for dx in [-HALF_W * (1.0 - u), HALF_W * (1.0 - u)] {
            let d = Rect::new(x + dx - STROKE / 2.0, y + dy - STROKE / 2.0, STROKE, STROKE);
            cx.scene.quad(Quad::fill(d, c).rounded(STROKE / 2.0));
        }
    }
}

fn inside(r: Rect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

impl Widget for Button {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        let pad = taffy::LengthPercentage::length(self.pad());
        Style {
            size: taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(H),
            },
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(self.size.min_width()),
                height: taffy::LengthPercentageAuto::auto(),
            },
            padding: taffy::Rect {
                left: pad,
                right: pad,
                top: taffy::LengthPercentage::length(0.0),
                bottom: taffy::LengthPercentage::length(0.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let line = cx.text.shape_line(
            &self.title,
            &[],
            theme::TEXT.get(),
            &ui_style(theme::UI_FONT_SIZE),
            cx.scale,
        );
        // The measured size is the outer size: include the side padding
        // and the ▾.
        let icon = if self.icon.is_some() {
            ICON + ICON_GAP
        } else {
            0.0
        };
        let menu = if self.menu.is_some() { MENU_W } else { 0.0 };
        (line.width / cx.scale + icon + 2.0 * self.pad() + menu, H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let hovered = cx.is_hovered() && self.live();
        let now = Instant::now();
        let fade = self.fade_at(now);
        let settled = fade == if self.loading { 1.0 } else { 0.0 };
        if !settled {
            cx.set_needs_display_at(now + theme::motion::FRAME);
        }
        self.flash = self.flash.filter(|until| now < *until);
        if let Some(until) = self.flash {
            cx.set_needs_display_at(until);
        }
        let pressed = self.pressed || self.flash.is_some();
        let radius = self.radius();
        // The outline, and the divider's colour.
        let mut grown = false;
        let divider = if self.glass {
            use theme::motion::{HOVER, PRESS, RELEASE};
            self.hover.set(hovered, HOVER);
            self.press
                .set(pressed, if pressed { PRESS } else { RELEASE });
            if self.hover.time() < 1.0 || self.press.time() < 1.0 {
                cx.set_needs_display_at(now + theme::motion::FRAME);
            }
            let glass = self.glass_at(b);
            cx.scene.glass(glass);
            // The focus border goes round the outside, against its edge, so
            // the rim's light is never covered; it comes out from under it.
            self.focus.follow(cx);
            let out = FOCUSED_WIDTH * self.focus.progress();
            let (gx, gy) = (b.w * glass.grow / 2.0 + out, b.h * glass.grow / 2.0 + out);
            let ring = Rect::new(b.x - gx, b.y - gy, b.w + 2.0 * gx, b.h + 2.0 * gy);
            let rest = theme::FOCUS_RING.with_alpha(0.0);
            self.focus.draw(cx, ring, radius + gy, rest);
            // Its content grows with it, as one image (the glass itself
            // can't be in it: it reads what's under the button).
            if glass.grow > 0.0 {
                let mid = (b.x + b.w / 2.0, b.y + b.h / 2.0);
                cx.scene
                    .push_group_scaled(b, 1.0, (0.0, 0.0), 1.0 + glass.grow, mid);
                grown = true;
            }
            let text = self.text_color();
            text.with_alpha(text.a * 0.25)
        } else if self.outlined {
            let edge = theme::POPUP_BORDER.get();
            self.focus.draw(cx, b, radius, edge);
            edge
        } else {
            let (bg, border) = match (self.default, pressed, hovered) {
                _ if !self.enabled => (theme::BUTTON_DISABLED, theme::BUTTON_DISABLED_BORDER),
                (true, true, _) => (theme::BUTTON_DEFAULT_PRESSED, theme::BUTTON_DEFAULT_BORDER),
                (true, false, true) => (theme::BUTTON_DEFAULT_HOVER, theme::BUTTON_DEFAULT_BORDER),
                (true, false, false) => (theme::BUTTON_DEFAULT, theme::BUTTON_DEFAULT_BORDER),
                (false, true, _) => (theme::BUTTON_PRESSED, theme::BUTTON_BORDER),
                (false, false, true) => (theme::BUTTON_HOVER, theme::BUTTON_HOVER_BORDER),
                (false, false, false) => (theme::BUTTON, theme::BUTTON_BORDER),
            };
            cx.scene.quad(Quad::fill(b, bg.get()).rounded(radius));
            self.focus.draw(cx, b, radius, border.get());
            // On the default's blue its border vanishes (light): use its
            // text, faint.
            if self.default && self.enabled {
                theme::BUTTON_DEFAULT_TEXT.with_alpha(0.35)
            } else {
                border.get()
            }
        };
        let color = self.text_color();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(sc, c, _)| *sc != s || *c != color)
        {
            let style = ui_style(theme::UI_FONT_SIZE);
            let line = cx.text.shape_line(&self.title, &[], color, &style, s);
            self.shaped = Some((s, color, line));
        }
        let line = self.shaped.as_ref().unwrap().2.clone();
        // The content fades out as the spinner fades in.
        let opacity = if self.enabled { 1.0 } else { 0.45 } * (1.0 - fade);
        let a = self.action_rect(b);
        let icon_w = if self.icon.is_some() {
            ICON + ICON_GAP
        } else {
            0.0
        };
        let mut x = ((a.x + (a.w - line.width / s - icon_w) / 2.0) * s).round() / s;
        if let Some(icon) = &self.icon {
            let y = ((b.y + (b.h - ICON) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), ICON, opacity);
            x += icon_w;
        }
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        if opacity > 0.0 {
            cx.text
                .paint_line_with_opacity(cx.scene, &line, (x, y), opacity);
        }
        if fade > 0.0 {
            let r = Rect::new(
                ((a.x + (a.w - SPINNER) / 2.0) * s).round() / s,
                ((b.y + (b.h - SPINNER) / 2.0) * s).round() / s,
                SPINNER,
                SPINNER,
            );
            let c = if self.default && !self.outlined && self.enabled {
                color
            } else {
                theme::UI_TEXT_SECONDARY.get()
            };
            super::tabs::draw_spinner_in(cx, r, self.spin, c.with_alpha(c.a * fade));
        }
        if let Some(m) = self.menu_rect(b) {
            // The divider: 1 device px, 16 px tall, centred.
            let dx = (m.x * s).round() / s;
            cx.scene.quad(Quad::fill(
                Rect::new(dx, b.y + (b.h - 16.0) / 2.0, 1.0 / s, 16.0),
                divider,
            ));
            if self.default && !self.outlined && self.enabled {
                // Icons can't be tinted, and the grey one vanishes on the
                // default's blue: draw it in the button's text colour.
                let c = Color {
                    a: 0.8 * (1.0 - fade),
                    ..color
                };
                chevron(cx, m.x + m.w / 2.0, b.y + b.h / 2.0, c);
            } else {
                let cy = ((m.y + (m.h - CHEVRON) / 2.0) * s).round() / s;
                let cx_ = ((m.x + (m.w - CHEVRON) / 2.0) * s).round() / s;
                cx.text.paint_icon(
                    cx.scene,
                    crate::icons::chevron_down(),
                    (cx_, cy),
                    CHEVRON,
                    0.8 * opacity,
                );
            }
        }
        if grown {
            cx.scene.pop_group();
        }
    }

    /// Glass's focus border is outside its frame, and pressed it grows.
    fn overdraw(&self) -> f32 {
        if self.glass {
            GLASS_MAX_GROW / 2.0 + FOCUSED_WIDTH
        } else {
            0.0
        }
    }

    /// Glass reads past its frame: anything changing there changes it.
    fn backdrop_area(&self, frame: Rect) -> Option<Rect> {
        self.glass.then(|| self.glass_at(frame).area())
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            // An outline doesn't change on hover: nothing to repaint.
            Event::MouseEntered | Event::MouseExited => {
                if !self.outlined && !self.loading {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { .. } if !self.live() => true,
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if self.menu_rect(cx.bounds()).is_some_and(|m| inside(m, *pos)) {
                    self.open_menu(cx);
                } else {
                    self.tracking = true;
                    self.pressed = true;
                    if !self.outlined {
                        cx.set_needs_display();
                    }
                }
                true
            }
            Event::MouseDown { .. } => true,
            Event::MouseDragged { .. } | Event::MouseUp { .. } if !self.tracking => true,
            Event::MouseDragged { pos } => {
                let p = inside(self.action_rect(cx.bounds()), *pos);
                if p != self.pressed {
                    self.pressed = p;
                    if !self.outlined {
                        cx.set_needs_display();
                    }
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                self.tracking = false;
                self.pressed = false;
                if !self.outlined {
                    cx.set_needs_display();
                }
                if inside(self.action_rect(cx.bounds()), *pos) {
                    self.click(cx);
                }
                true
            }
            // Space is not a command (it's unmapped), so it arrives raw.
            Event::KeyDown(k) if matches!(k.logical_key, Key::Named(NamedKey::Space)) => {
                // Taken while loading too, so it doesn't reach the window.
                self.key_click(cx);
                true
            }
            Event::FocusGained | Event::FocusLost => {
                // The focus ring extends 2 px outside the frame.
                let b = cx.bounds();
                cx.set_needs_display_in(Rect::new(b.x - 3.0, b.y - 3.0, b.w + 6.0, b.h + 6.0));
                true
            }
            _ => false,
        }
    }

    /// Return presses a focused button (`insertNewline`); ↓ opens a split
    /// button's menu.
    fn perform(&mut self, cx: &mut EventCx, action: &crate::kit::Action) -> bool {
        use crate::kit::actions::*;
        if *action == INSERT_NEWLINE {
            self.key_click(cx);
            return true;
        }
        if *action == MOVE_DOWN && self.menu.is_some() {
            self.open_menu(cx);
            return true;
        }
        false
    }

    fn validate(&self, action: &crate::kit::Action) -> bool {
        use crate::kit::actions::*;
        *action == INSERT_NEWLINE || (*action == MOVE_DOWN && self.menu.is_some())
    }

    /// Not while loading: a click on it doesn't focus it (one focused
    /// before keeps its focus).
    fn accepts_focus(&self) -> bool {
        self.live() && self.focusable
    }

    /// A button; split, a group of two (the action and the ▾, a menu
    /// popup).
    fn accessibility(&mut self, cx: &mut AccessCx) {
        let b = cx.bounds;
        if self.loading {
            cx.node.set_busy();
        }
        let Some(m) = self.menu_rect(b) else {
            cx.node.set_role(accesskit::Role::Button);
            cx.node.set_label(self.title.as_str());
            if !self.enabled {
                cx.node.set_disabled();
            }
            cx.node.add_action(accesskit::Action::Click);
            cx.node.add_action(accesskit::Action::Focus);
            return;
        };
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(self.title.as_str());
        let a = self.action_rect(b);
        for (k, (label, r)) in [(self.title.clone(), a), (self.menu_title.clone(), m)]
            .into_iter()
            .enumerate()
        {
            let mut n = accesskit::Node::new(accesskit::Role::Button);
            n.set_label(label);
            n.set_bounds(cx.rect(r));
            if self.live() {
                n.add_action(accesskit::Action::Click);
            } else {
                n.set_disabled();
            }
            if k == 1 {
                n.set_has_popup(accesskit::HasPopup::Menu);
            }
            cx.add_virtual_child(k as u32, n);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        if action != accesskit::Action::Click {
            return false;
        }
        match virtual_child {
            Some(1) => self.open_menu(cx),
            _ => self.key_click(cx),
        }
        true
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::kit::widgets::Panel;
    use crate::kit::{WidgetId, WidgetTree, actions};

    fn one(tree: &mut WidgetTree, b: Button) -> (WidgetId, oxide_render::TextSystem) {
        let root = tree.add(Panel::new(Style {
            align_items: taffy::AlignItems::FLEX_START,
            ..Default::default()
        }));
        tree.set_root(root);
        let id = tree.add_child(root, b);
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((400.0, 100.0), 2.0, &mut ts);
        (id, ts)
    }

    /// An outlined button draws as the split button did: a 1 px
    /// `POPUP_BORDER` outline rounded 5 px and no fill, the same pressed
    /// as at rest and whether or not it's the default.
    #[test]
    fn an_outlined_button_is_a_border_with_no_fill_in_any_state() {
        for default in [false, true] {
            for pressed in [false, true] {
                let mut tree = WidgetTree::new();
                let mut b = Button::new("Outlined").outlined();
                if default {
                    b = b.default_button();
                }
                let (id, mut ts) = one(&mut tree, b);
                tree.get_mut_quiet::<Button>(id).unwrap().pressed = pressed;
                let mut scene = oxide_render::Scene::new(2.0);
                tree.paint(&mut scene, &mut ts);
                let f = tree.frame(id);
                let quads: Vec<_> = scene
                    .quads()
                    .filter(|q| q.bounds.x >= f.x && q.bounds.y >= f.y)
                    .collect();
                assert_eq!(quads.len(), 1, "one outline ({default}, {pressed})");
                let q = quads[0];
                assert_eq!(q.background.a, 0.0, "no fill ({default}, {pressed})");
                assert_eq!(q.border_color, theme::POPUP_BORDER.get());
                assert_eq!((q.border_width, q.corner_radius), (1.0, 5.0));
            }
        }
    }

    /// Glass is one capsule and no quads of its own, in its state's tint;
    /// it and an outline replace each other. A change near it repaints all
    /// it reads, one further off doesn't.
    #[test]
    fn a_glass_button_repaints_with_what_is_around_it() {
        let mut tree = WidgetTree::new();
        let (id, mut ts) = one(&mut tree, Button::new("Glass").outlined().glass());
        let f = tree.frame(id);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut ts);
        let g = *scene.glasses().next().expect("glass");
        assert_eq!((g.bounds, g.corner_radius), (f, H / 2.0));
        assert_eq!(g.tint, theme::GLASS.get());
        assert!(scene.quads().all(|q| q.border_color.a == 0.0), "no outline");

        let beside = Rect::new(f.x + f.w + GLASS_REACH - 2.0, f.y, 1.0, 1.0);
        scene.clear(2.0);
        tree.invalidate(beside);
        let painted = tree.paint(&mut scene, &mut ts).unwrap();
        let area = g.area();
        assert!(
            painted
                .iter()
                .any(|r| r.x <= area.x.max(0.0) && r.x + r.w >= area.x + area.w),
            "{painted:?}"
        );
        assert_eq!(scene.glasses().count(), 1);

        scene.clear(2.0);
        let far = Rect::new(f.x + f.w + GLASS_REACH + 5.0, f.y, 1.0, 1.0);
        tree.invalidate(far);
        assert_eq!(tree.paint(&mut scene, &mut ts), Some(vec![far]));

        // Pressed, it starts from where it was, then grows, its light gone
        // round and its content with it; let go, it turns back from there.
        let mut press = |on: bool, elapsed: Duration| {
            tree.get_mut::<Button>(id).unwrap().pressed = on;
            tree.layout((400.0, 100.0), 2.0, &mut ts);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut ts);
            let b = tree.get_mut::<Button>(id).unwrap();
            b.press.since = Some(Instant::now() - elapsed);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut ts);
            (*scene.glasses().next().unwrap(), scene.group_count())
        };
        let (begun, _) = press(true, Duration::ZERO);
        assert!(begun.grow < 0.01, "{begun:?}");
        let (pressed, groups) = press(true, Duration::from_secs(1));
        assert_eq!(pressed.tint, theme::GLASS_PRESSED.get());
        assert!(pressed.grow > 0.03 && pressed.shine == 1.0 && pressed.turn > 0.0);
        assert_eq!((pressed.area(), groups), (g.area(), 1));
        let (leaving, _) = press(false, Duration::from_millis(40));
        assert!(leaving.grow > 0.0 && leaving.grow < pressed.grow);
        let (rest, groups) = press(false, Duration::from_secs(1));
        assert_eq!((rest, groups), (g, 0));
        assert!(!Button::new("Outlined").glass().outlined().glass);

        // Focused, its border is round the outside, against its edge, and
        // within what it may draw on.
        tree.set_focus(Some(id));
        tree.paint(&mut scene, &mut ts);
        std::thread::sleep(crate::kit::focus::DURATION + Duration::from_millis(20));
        scene.clear(2.0);
        tree.invalidate(f);
        tree.paint(&mut scene, &mut ts);
        let ring = scene.quads().find(|q| q.border_color.a == 1.0).unwrap();
        assert_eq!((ring.bounds.x, ring.bounds.w), (f.x - 2.0, f.w + 4.0));
        assert_eq!(ring.corner_radius, H / 2.0 + 2.0);
        assert_eq!(scene.glasses().next(), Some(&g));

        // Rounded, it has a filled button's sides.
        let compact = |b: Button| b.size(ButtonSize::Compact);
        let rounded = compact(Button::new("Glass").glass_shaped(GlassShape::Rounded));
        assert_eq!(
            (rounded.radius(), rounded.pad()),
            (GLASS_RADIUS, ButtonSize::Compact.pad())
        );
        assert_eq!(rounded.glass_at(f).corner_radius, GLASS_RADIUS);
        assert_eq!(compact(Button::new("Glass").glass()).pad(), 12.0);
    }

    /// Clicked from the keyboard, it acts at once and is drawn pressed for
    /// a moment, then lets go on its own; disabled, neither.
    #[test]
    fn a_key_click_shows_as_a_press() {
        for glass in [false, true] {
            let hits = Rc::new(RefCell::new(0));
            let h = hits.clone();
            let mut b = Button::new("Run").on_click(move |_| *h.borrow_mut() += 1);
            if glass {
                b = b.glass();
            }
            let mut tree = WidgetTree::new();
            let (id, mut ts) = one(&mut tree, b);
            let mut scene = oxide_render::Scene::new(2.0);
            let mut fill = |tree: &mut WidgetTree| {
                scene.clear(2.0);
                tree.invalidate(tree.frame(id));
                tree.paint(&mut scene, &mut ts);
                scene.quads().next().map(|q| q.background)
            };
            fill(&mut tree);
            tree.set_focus(Some(id));
            tree.perform_action(&actions::INSERT_NEWLINE);
            assert_eq!(*hits.borrow(), 1);
            let color = fill(&mut tree);
            if glass {
                assert!(tree.get_mut::<Button>(id).unwrap().press.on);
            } else {
                assert_eq!(color, Some(theme::BUTTON_PRESSED.get()));
            }
            std::thread::sleep(theme::motion::PRESS + Duration::from_millis(20));
            let color = fill(&mut tree);
            if glass {
                assert!(!tree.get_mut::<Button>(id).unwrap().press.on);
            } else {
                assert_eq!(color, Some(theme::BUTTON.get()));
            }

            tree.get_mut::<Button>(id).unwrap().set_enabled(false);
            tree.perform_action(&actions::INSERT_NEWLINE);
            assert_eq!(*hits.borrow(), 1);
            assert!(tree.get_mut::<Button>(id).unwrap().flash.is_none());
        }
    }

    /// Any variant can be split: a press on the ▾ opens the menu at once
    /// and never clicks; the action clicks on release; ↓ opens the menu.
    /// An outlined one repaints nothing on hover.
    #[test]
    fn a_split_button_tells_its_parts_apart_in_every_variant() {
        for (default, outlined) in [(false, false), (true, false), (false, true)] {
            let hits = Rc::new(RefCell::new(Vec::new()));
            let (h1, h2) = (hits.clone(), hits.clone());
            let mut b = Button::new("New Session")
                .size(ButtonSize::Compact)
                .on_click(move |_| h1.borrow_mut().push("action"))
                .menu(move |_| h2.borrow_mut().push("menu"));
            if default {
                b = b.default_button();
            }
            if outlined {
                b = b.outlined();
            }
            let mut tree = WidgetTree::new();
            let (id, mut ts) = one(&mut tree, b);
            let f = tree.frame(id);
            let (act, menu) = ((f.x + 10.0, f.y + 10.0), (f.x + f.w - 8.0, f.y + 10.0));
            tree.mouse_down(menu, MouseButton::Left, 1);
            assert_eq!(*hits.borrow(), ["menu"], "the ▾ opens on the press");
            tree.mouse_up(menu, MouseButton::Left);
            tree.mouse_down(act, MouseButton::Left, 1);
            assert_eq!(hits.borrow().len(), 1, "the action waits for the release");
            tree.mouse_up(act, MouseButton::Left);
            tree.set_focus(Some(id));
            tree.perform_action(&actions::MOVE_DOWN);
            assert_eq!(*hits.borrow(), ["menu", "action", "menu"]);
            if outlined {
                let mut scene = oxide_render::Scene::new(2.0);
                tree.paint(&mut scene, &mut ts);
                tree.mouse_moved(act);
                tree.mouse_moved((act.0 + 10.0, act.1 + 2.0));
                assert_eq!(tree.paint(&mut scene, &mut ts), Some(vec![]));
            }
        }
    }

    /// Loading, it can't be pressed (no click, menu or Return), fades its
    /// title out and a spinner in at its centre, then settles; done, it
    /// clicks again and its title fades back.
    #[test]
    fn a_loading_button_spins_and_cant_be_pressed() {
        let hits = Rc::new(RefCell::new(Vec::new()));
        let (h1, h2) = (hits.clone(), hits.clone());
        let b = Button::new("Install")
            .default_button()
            .on_click(move |_| h1.borrow_mut().push("action"))
            .menu(move |_| h2.borrow_mut().push("menu"));
        let mut tree = WidgetTree::new();
        let (id, mut ts) = one(&mut tree, b);
        let w = tree.frame(id).w;
        // Its fades, done: as if they'd begun a second ago.
        let settle = |tree: &mut WidgetTree| {
            let b = tree.get_mut_quiet::<Button>(id).unwrap();
            b.fade.1 = Instant::now() - std::time::Duration::from_secs(1);
        };
        tree.get_mut::<Button>(id).unwrap().set_loading(true);
        settle(&mut tree);
        tree.layout((400.0, 100.0), 2.0, &mut ts);
        assert_eq!(tree.frame(id).w, w, "it keeps its size");
        let f = tree.frame(id);
        let (act, menu) = ((f.x + 10.0, f.y + 10.0), (f.x + f.w - 8.0, f.y + 10.0));
        for at in [act, menu] {
            tree.mouse_down(at, MouseButton::Left, 1);
            tree.mouse_up(at, MouseButton::Left);
        }
        tree.set_focus(Some(id));
        tree.perform_action(&actions::INSERT_NEWLINE);
        tree.perform_action(&actions::MOVE_DOWN);
        assert!(hits.borrow().is_empty(), "nothing while loading");
        assert!(!tree.get_mut_quiet::<Button>(id).unwrap().pressed);
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut ts);
        assert_eq!(scene.sprite_count(), 0, "the title has faded out");
        // The spinner: small round quads in the middle of the action.
        let a = tree.get_mut_quiet::<Button>(id).unwrap().action_rect(f);
        let mid = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        let dots = scene
            .quads()
            .filter(|q| q.bounds.w < 3.0 && (q.bounds.x - mid.0).abs() < SPINNER / 2.0 + 1.0)
            .count();
        assert!(dots > 3, "a spinner ({dots} dots)");
        tree.get_mut::<Button>(id).unwrap().set_loading(false);
        settle(&mut tree);
        tree.mouse_down(act, MouseButton::Left, 1);
        tree.mouse_up(act, MouseButton::Left);
        assert_eq!(*hits.borrow(), ["action"], "done, it clicks");
        let mut scene = oxide_render::Scene::new(2.0);
        tree.paint(&mut scene, &mut ts);
        assert!(scene.sprite_count() > 0, "its title is back");
    }

    /// Regular is the dialog button (14 px sides, at least 72 wide);
    /// Compact has 8 px sides and no least width. A ▾ adds its 24 px.
    #[test]
    fn sizes_set_the_sides_and_least_width() {
        let width = |b: Button| {
            let mut tree = WidgetTree::new();
            let (id, _) = one(&mut tree, b);
            tree.frame(id).w
        };
        let regular = width(Button::new("OK"));
        let compact = width(Button::new("OK").size(ButtonSize::Compact));
        assert_eq!(regular, 72.0, "a short title gets the least width");
        assert!(compact < 50.0, "{compact}");
        let long = "Run All Tests in the Project";
        let (r, c) = (
            width(Button::new(long)),
            width(Button::new(long).size(ButtonSize::Compact)),
        );
        assert!((r - c - 12.0).abs() < 0.01, "6 px less a side: {r} {c}");
        let split = width(Button::new(long).size(ButtonSize::Compact).menu(|_| {}));
        assert!((split - c - MENU_W).abs() < 0.01, "{split} {c}");
    }
}
