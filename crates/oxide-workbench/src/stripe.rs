//! A tool-window stripe button: an icon (or a short label) in a rounded square,
//! highlighted while its tool window is shown. Clicking sends the tool
//! window's toggle action along the responder chain; dragging it moves the
//! tool window, as IntelliJ's (D-383): the button reports where it's
//! dragged and dropped, and [`DockPreview`] shows where it would go.
//! While a button's dragged, [`StripeSlot`] marks where it would land
//! in the stripe, as a dragged tab's slot does (D-344): it and the
//! buttons slide to their places within a group ([`Glide`]); moving to
//! another group, the old slot shrinks and fades as the new one grows
//! in (D-435).

use std::time::Instant;

use oxide_render::{Icon, Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget};
use oxide_ui::theme;

/// A button's icon (or label) while the window is in the background, as
/// RustRover's (D-249: measured 0.52–0.60 of the focused contrast).
const INACTIVE_OPACITY: f32 = 0.55;

pub struct StripeButton {
    label: String,
    icon: Option<Icon>,
    title: String,
    action: Action,
    pub selected: bool,
    /// Set before the action goes out, so the toggle knows it was a click.
    clicked: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    /// Its shortcut, as shown in its tooltip (`⌘1`; D-164).
    keys: Option<String>,
    /// In the right stripe: its highlight's insets are mirrored (D-188).
    right: bool,
    /// A count over its icon (unread notifications, D-326).
    badge: Option<String>,
    /// Where drags are reported (D-383), where the press was, and whether
    /// it has become a drag.
    drags: Option<Drags>,
    pressed: Option<(f32, f32)>,
    dragging: bool,
    /// Sliding to where layout puts it while another button's dragged.
    glide: Glide,
}

/// The time constant of a slide, as tabs moving aside for a dragged
/// one (D-344).
const GLIDE_EASE: f32 = theme::motion::TAB_SETTLE.as_secs_f32();
/// The farthest a slide starts from (a button and a bit: the gap moving
/// past a button, or the divider showing).
const GLIDE_MAX: f32 = 48.0;
/// A slot's scale when it's barely there (growing in, shrinking out).
const SLOT_MIN_SCALE: f32 = 0.5;

/// A stripe item's vertical slide (D-435): while on, a move layout makes
/// is drawn from where it was, easing to where it is, as tabs moving
/// aside (D-344). Off (or instant), it's drawn where it is.
#[derive(Default)]
pub struct Glide {
    on: bool,
    /// Where layout last put it (window px).
    laid: Option<f32>,
    /// Drawn this far from where it's laid out.
    offset: f32,
    tick: Option<Instant>,
}

impl Glide {
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
        if !on {
            self.offset = 0.0;
            self.tick = None;
        }
    }

    /// Forget where it was: its next place isn't slid to.
    pub fn reset(&mut self) {
        self.laid = None;
        self.offset = 0.0;
    }

    /// Where to draw it, laid out at `y`, now: the offset from `y`.
    pub fn step(&mut self, y: f32) -> f32 {
        let now = Instant::now();
        let instant = theme::motion::instant();
        if self.on && !instant {
            let dt = self
                .tick
                .map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(0.1));
            self.offset *= (-dt / GLIDE_EASE).exp();
            if let Some(was) = self.laid {
                self.offset = (self.offset + was - y).clamp(-GLIDE_MAX, GLIDE_MAX);
            }
            if self.offset.abs() < 0.25 {
                self.offset = 0.0;
            }
        } else {
            self.offset = 0.0;
        }
        self.laid = Some(y);
        self.tick = Some(now);
        self.offset
    }

    /// Still moving (draw again next frame).
    pub fn moving(&self) -> bool {
        self.offset != 0.0
    }

    /// While moving, what it covers: `r` and where it'll be drawn next.
    fn damage(&self, r: Rect) -> Rect {
        let top = r.y.min(r.y - self.offset) - 1.0;
        let bottom = (r.y + r.h).max(r.y + r.h - self.offset) + 1.0;
        Rect::new(r.x, top, r.w, bottom - top)
    }
}

/// A stripe button's drag (D-383), for the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum StripeDrag {
    /// Dragged to a point (window px): its tool window's action, its icon.
    Move(Action, (f32, f32)),
    /// Let go there.
    Drop(Action, (f32, f32)),
    /// Its window's header dragged (D-395): to a point, and whether it
    /// was let go there. It can land on a stripe, as a button does, or
    /// over the window, where the nearest place takes it.
    Header(Action, (f32, f32), bool),
}

pub type Drags = std::rc::Rc<std::cell::RefCell<Vec<StripeDrag>>>;

/// How far the mouse moves with the button down before it's a drag.
const DRAG_START: f32 = 4.0;

impl StripeButton {
    /// Its window's name, changed.
    pub fn set_title(&mut self, title: &str) {
        self.title = title.to_string();
    }

    /// Its icon, title and shortcut (the Switcher's rows, S23).
    pub fn icon_shown(&self) -> Option<&Icon> {
        self.icon.as_ref()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn shortcut(&self) -> Option<&str> {
        self.keys.as_deref()
    }

    pub fn new(label: &str, title: &str, action: Action) -> Self {
        Self {
            label: label.to_string(),
            icon: None,
            title: title.to_string(),
            action,
            selected: false,
            clicked: None,
            keys: None,
            right: false,
            badge: None,
            drags: None,
            pressed: None,
            dragging: false,
            glide: Glide::default(),
        }
    }

    /// Slide to where layout puts it (another button's being dragged,
    /// D-435), or stop sliding.
    pub fn set_gliding(&mut self, on: bool) {
        self.glide.set_on(on);
    }

    /// Report drags to `drags` (D-383).
    pub fn on_drag(mut self, drags: Drags) -> Self {
        self.drags = Some(drags);
        self
    }

    /// Its icon (the drag's picture).
    pub fn icon_ref(&self) -> Option<&Icon> {
        self.icon.as_ref()
    }

    /// Its short label, for a button without an icon.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// In the right stripe.
    /// On the right stripe or not (moved there, D-241); repaint after.
    /// Show `count` over the icon (OpenIDEA's badge; "99+" past 99), or
    /// nothing for 0. Whether it changed (repaint then).
    pub fn set_badge(&mut self, count: usize) -> bool {
        let badge = match count {
            0 => None,
            n if n > 99 => Some("99+".to_string()),
            n => Some(n.to_string()),
        };
        std::mem::replace(&mut self.badge, badge.clone()) != badge
    }

    pub fn set_right(&mut self, right: bool) {
        self.right = right;
    }

    pub fn right(mut self, right: bool) -> Self {
        self.right = right;
        self
    }

    /// The highlight in `b`: IntelliJ's button less its icon padding, on
    /// the islands' side of the stripe (D-188).
    fn highlight(&self, b: Rect) -> Rect {
        highlight(b, self.right)
    }

    /// The shortcut its tooltip shows (`cmd+1`).
    pub fn keys(mut self, keys: Option<&str>) -> Self {
        self.keys = keys
            .and_then(oxide_ui::kit::Keystroke::parse)
            .map(|k| k.display_mac());
        self
    }

    pub fn on_click(mut self, flag: std::rc::Rc<std::cell::Cell<bool>>) -> Self {
        self.clicked = Some(flag);
        self
    }

    pub fn icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon;
        self
    }
}

impl StripeButton {
    fn toggle(&mut self, cx: &mut EventCx) {
        if let Some(c) = &self.clicked {
            c.set(true);
        }
        cx.dispatch_action(self.action.clone());
    }
}

/// What a stripe button's drag would do (D-383), drawn over the window:
/// where its window would dock (a tinted area), where its button would go
/// (a line in the stripe), and the button itself under the pointer. The
/// mouse goes through it.
pub struct DockPreview {
    pub icon: Option<Icon>,
    pub label: String,
    /// The pointer (window px).
    pub at: (f32, f32),
    /// The line where the button would go, and the area it would dock to;
    /// none where it can't go.
    pub slot: Option<Rect>,
    pub area: Option<Rect>,
}

impl Widget for DockPreview {
    fn hit_testable(&self) -> bool {
        false
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let accent = theme::ACCENT.get();
        if let Some(a) = self.area {
            cx.scene.quad(
                Quad::fill(a, accent.with_alpha(0.10))
                    .rounded(theme::metrics().island_radius)
                    .border(1.0, accent.with_alpha(0.6)),
            );
        }
        if let Some(l) = self.slot {
            cx.scene.quad(Quad::fill(l, accent).rounded(1.0));
        }
        // The button, under the pointer.
        let (w, h) = theme::metrics().stripe_button;
        let b = Rect::new(self.at.0 - w / 2.0, self.at.1 - h / 2.0, w, h);
        let m = theme::metrics();
        let inner = Rect::new(b.x + 4.0, b.y + 4.0, b.w - 8.0, b.h - 8.0);
        cx.scene.quad(
            Quad::fill(inner, theme::STRIPE_SELECTED.get().with_alpha(0.85))
                .rounded(m.stripe_radius),
        );
        let s = cx.scale;
        if let Some(icon) = &self.icon {
            let size = m.stripe_icon.min(inner.w);
            let x = ((inner.x + (inner.w - size) / 2.0) * s).round() / s;
            let y = ((inner.y + (inner.h - size) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), size, 0.9);
        } else {
            let line = cx
                .text
                .shape_line(&self.label, &[], theme::TEXT.get(), &ui_style(11.0), s);
            let x = inner.x + (inner.w - line.width / s) / 2.0;
            let y = inner.y + (inner.h - line.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &line, (x, y));
        }
    }

    oxide_ui::impl_as_any!();
}

/// Where a dragged stripe button would land (D-435): a recessed slot
/// (`STRIPE_DROP_SLOT`) the size of a button's highlight, as a dragged
/// tab's (D-344). It slides within its group, grows in where it appears, and
/// a `leaving` one (left where the slot was, out of the layout) shrinks
/// and fades out.
pub struct StripeSlot {
    right: bool,
    glide: Glide,
    /// When it started growing in (or shrinking out).
    since: Option<Instant>,
    leaving: bool,
    /// Where it's put, when `leaving` (from the stripe's corner).
    at: (f32, f32),
}

impl StripeSlot {
    pub fn new(right: bool) -> Self {
        let mut glide = Glide::default();
        glide.set_on(true);
        Self {
            right,
            glide,
            since: Some(Instant::now()),
            leaving: false,
            at: (0.0, 0.0),
        }
    }

    /// A slot shrinking out at `at` (from the stripe's top left), taking
    /// no room.
    pub fn leaving(right: bool, at: (f32, f32)) -> Self {
        Self {
            leaving: true,
            at,
            ..Self::new(right)
        }
    }

    /// It's moved to another group: grow in there, without sliding.
    pub fn appear(&mut self, right: bool) {
        self.right = right;
        self.glide.reset();
        self.since = Some(Instant::now());
    }

    /// How far it's grown in (or, leaving, still there): 0 to 1.
    fn presence(&self) -> f32 {
        let d = theme::motion::duration(theme::motion::FADE).as_secs_f32();
        let t = match self.since {
            Some(s) if d > 0.0 => (s.elapsed().as_secs_f32() / d).min(1.0),
            _ => 1.0,
        };
        let t = theme::motion::EASE_FADE.at(t);
        if self.leaving { 1.0 - t } else { t }
    }

    /// Done growing or shrinking.
    pub fn settled(&self) -> bool {
        let p = self.presence();
        if self.leaving { p <= 0.0 } else { p >= 1.0 }
    }
}

impl Widget for StripeSlot {
    fn hit_testable(&self) -> bool {
        false
    }

    fn style(&self) -> Style {
        let (w, h) = theme::metrics().stripe_button;
        let mut s = Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(w),
                height: Dimension::length(h),
            },
            ..Default::default()
        };
        if self.leaving {
            use oxide_ui::kit::taffy::{LengthPercentageAuto, Position};
            s.position = Position::Absolute;
            s.inset = oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(self.at.0),
                top: LengthPercentageAuto::length(self.at.1),
                right: LengthPercentageAuto::auto(),
                bottom: LengthPercentageAuto::auto(),
            };
        }
        s
    }

    fn overdraw(&self) -> f32 {
        GLIDE_MAX
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let offset = if self.leaving {
            0.0
        } else {
            self.glide.step(b.y)
        };
        let p = self.presence();
        let animating = self.glide.moving() || !self.settled();
        if animating {
            let next = Instant::now() + theme::motion::FRAME;
            cx.set_needs_display_in_at(self.glide.damage(b), next);
        }
        if p <= 0.0 {
            return;
        }
        let h = highlight(b, self.right);
        let scale = SLOT_MIN_SCALE + (1.0 - SLOT_MIN_SCALE) * p;
        let (w, hh) = (h.w * scale, h.h * scale);
        let r = Rect::new(
            h.x + (h.w - w) / 2.0,
            h.y + offset + (h.h - hh) / 2.0,
            w,
            hh,
        );
        let c = theme::STRIPE_DROP_SLOT.get();
        cx.scene.quad(
            Quad::fill(r, c.with_alpha(c.a * p)).rounded(theme::metrics().stripe_radius * scale),
        );
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::GenericContainer);
    }

    oxide_ui::impl_as_any!();
}

/// A button's highlight in `b`: IntelliJ's button less its icon padding,
/// on the islands' side of the stripe (D-188).
fn highlight(b: Rect, right: bool) -> Rect {
    let (top, left, bottom, r) = theme::metrics().stripe_inset;
    let (left, r) = if right { (r, left) } else { (left, r) };
    Rect::new(b.x + left, b.y + top, b.w - left - r, b.h - top - bottom)
}

impl Widget for StripeButton {
    /// Its tool window's name and shortcut, as IntelliJ's (D-164).
    /// IntelliJ's larger stripe tooltip, beside the button (D-240).
    fn rail_tooltip(&self) -> bool {
        true
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(match &self.keys {
            Some(k) => format!("{}  {k}", self.title),
            None => self.title.clone(),
        })
    }

    fn style(&self) -> Style {
        // IntelliJ's `StripeToolbar.Button.size` (D-188).
        let (w, h) = theme::metrics().stripe_button;
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(w),
                height: Dimension::length(h),
            },
            ..Default::default()
        }
    }

    fn overdraw(&self) -> f32 {
        // Only while it may slide: otherwise a repaint stays its own.
        if self.glide.on { GLIDE_MAX } else { 0.0 }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let bounds = cx.bounds();
        // Sliding aside for a dragged button (D-435).
        let offset = self.glide.step(bounds.y);
        if self.glide.moving() {
            let next = Instant::now() + theme::motion::FRAME;
            cx.set_needs_display_in_at(self.glide.damage(bounds), next);
        }
        let mut b = self.highlight(bounds);
        b.y += offset;
        // Dimmed while the window is in the background (D-249).
        let opacity = if cx.is_window_focused() {
            1.0
        } else {
            INACTIVE_OPACITY
        };
        let m = theme::metrics();
        let bg = if self.selected {
            Some(oxide_ui::theme::STRIPE_SELECTED)
        } else if cx.is_hovered() {
            Some(oxide_ui::theme::STRIPE_HOVER)
        } else {
            None
        };
        if let Some(bg) = bg {
            // The highlight dims with the icon (D-249).
            let bg = bg.get();
            let bg = bg.with_alpha(bg.a * opacity);
            cx.scene.quad(Quad::fill(b, bg).rounded(m.stripe_radius));
        }
        let s = cx.scale;
        if let Some(icon) = &self.icon {
            // IntelliJ's stripe icon size (20, compact 16), centred on
            // device pixels.
            let size = m.stripe_icon.min(b.w);
            let x = ((b.x + (b.w - size) / 2.0) * s).round() / s;
            let y = ((b.y + (b.h - size) / 2.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), size, opacity);
            // OpenIDEA's badge: 13 px tall, `#40434a`, 9 px semibold
            // `#d1d3d9`, 10 px in from the icon's left, 5 px above it.
            if let Some(text) = &self.badge {
                let style = oxide_render::TextStyle {
                    weight: 600.0,
                    ..ui_style(9.0)
                };
                let l =
                    cx.text
                        .shape_line(text, &[], oxide_ui::theme::UI_TEXT_LABEL.get(), &style, s);
                let w = (l.width / s + 6.0).max(13.0);
                // Over the icon: a layer draws its quads before its icons.
                cx.scene.push_layer();
                let r = oxide_render::Rect::new(x + 10.0, (y - 5.0).max(b.y), w, 13.0);
                cx.scene.quad(
                    Quad::fill(r, oxide_ui::theme::STRIPE_BADGE.with_alpha(opacity)).rounded(6.5),
                );
                cx.text.paint_line(
                    cx.scene,
                    &l,
                    (
                        ((r.x + (r.w - l.width / s) / 2.0) * s).round() / s,
                        ((r.y + (r.h - l.height / s) / 2.0) * s).round() / s,
                    ),
                );
            }
            return;
        }
        let color = if self.selected {
            theme::TEXT
        } else {
            theme::TEXT_MUTED
        };
        let color = color.get();
        let color = color.with_alpha(color.a * opacity);
        let line = cx
            .text
            .shape_line(&self.label, &[], color, &ui_style(11.0), s);
        let x = b.x + (b.w - line.width / s) / 2.0;
        let y = b.y + (b.h - line.height / s) / 2.0;
        cx.text
            .paint_line(cx.scene, &line, ((x * s).round() / s, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            // A click toggles its window on release; a drag moves the
            // window instead (D-383).
            Event::MouseDown { pos, .. } => {
                self.pressed = Some(*pos);
                self.dragging = false;
                if self.drags.is_none() {
                    self.toggle(cx);
                }
                true
            }
            Event::MouseDragged { pos } => {
                let (Some(start), Some(drags)) = (self.pressed, &self.drags) else {
                    return true;
                };
                if !self.dragging
                    && ((pos.0 - start.0).powi(2) + (pos.1 - start.1).powi(2)).sqrt() >= DRAG_START
                {
                    self.dragging = true;
                }
                if self.dragging {
                    drags
                        .borrow_mut()
                        .push(StripeDrag::Move(self.action.clone(), *pos));
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                let was = self.pressed.take();
                if self.drags.is_none() || was.is_none() {
                    return true;
                }
                if std::mem::take(&mut self.dragging) {
                    if let Some(d) = &self.drags {
                        d.borrow_mut()
                            .push(StripeDrag::Drop(self.action.clone(), *pos));
                    }
                    cx.set_needs_display();
                } else {
                    self.toggle(cx);
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.as_str());
        cx.node.set_toggled(if self.selected {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        });
    }

    oxide_ui::impl_as_any!();
}
