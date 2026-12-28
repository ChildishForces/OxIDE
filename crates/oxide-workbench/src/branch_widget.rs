//! The title bar's branch widget (D-257, as OpenIDEA's since D-317): at
//! the left of the title bar, after the window's own controls, the Git
//! branch: an icon (a branch; a commit when `HEAD` is detached), the
//! branch's name (or "Rebasing main" while an operation is stopped part
//! way), its incoming and outgoing markers, and a chevron. A click opens
//! the Branches popup under it; a click on the markers opens the
//! incoming and outgoing commits. Hidden outside a repository.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use oxide_ui::theme;

/// OpenIDEA's `.widget`: 8 px padding, 4 px gaps, at most 280 px wide.
const PAD: f32 = 8.0;
const GAP: f32 = 4.0;
const MAX_W: f32 = 280.0;
const ICON: f32 = 16.0;
const MARK: f32 = 12.0;
/// Between the incoming and outgoing markers.
const MARK_GAP: f32 = 3.0;
const CHEVRON: f32 = 14.0;
/// Its icons are IntelliJ's greys (#CED0D6); faded over the title bar
/// they come out as OpenIDEA's colours: muted (#8c8f95) and faint
/// (#5f6269).
const MUTED: f32 = 0.6;
const FAINT: f32 = 0.32;
/// `--bg-toolbar-hover` and `--bg-toolbar-pressed`.
const HOVER: oxide_ui::theme::Token = oxide_ui::theme::HOVER_STRONG;
const PRESSED: oxide_ui::theme::Token = oxide_ui::theme::PRESSED;

fn font() -> f32 {
    if theme::compact() { 12.0 } else { 13.0 }
}

fn height() -> f32 {
    if theme::compact() { 26.0 } else { 30.0 }
}

/// What the widget shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The version control system's name.
    pub system: &'static str,
    /// The branch, a detached commit's start, or an operation's title.
    pub text: String,
    /// `HEAD` is detached: a commit icon instead of the branch's.
    pub detached: bool,
    pub behind: u32,
    pub ahead: u32,
    pub tooltip: String,
}

/// Where a click went: the widget (its frame, for the popup), or its
/// markers (the incoming and outgoing commits).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Widget(Rect),
    Markers(Rect),
}

pub struct BranchWidget {
    /// `None`: no repository; the widget is empty.
    shown: Option<Shown>,
    hover: bool,
    pressed: bool,
    /// The Branches popup is open: it looks hovered.
    open: bool,
    shaped: Option<((f32, f32), String, ShapedLine)>,
    /// The markers' place (window px), for clicks.
    markers: Option<Rect>,
    clicked: Rc<Cell<Option<Click>>>,
}

impl BranchWidget {
    pub fn new(clicked: Rc<Cell<Option<Click>>>) -> Self {
        Self {
            shown: None,
            hover: false,
            pressed: false,
            open: false,
            shaped: None,
            markers: None,
            clicked,
        }
    }

    /// Show `shown` (`None` outside a repository); true if that changed
    /// (re-measure and repaint it then).
    pub fn set(&mut self, shown: Option<Shown>) -> bool {
        if self.shown == shown {
            return false;
        }
        self.shown = shown;
        true
    }

    /// The Branches popup opened or closed (it looks hovered while
    /// open); true if that changed.
    pub fn set_open(&mut self, open: bool) -> bool {
        std::mem::replace(&mut self.open, open) != open
    }

    fn markers_w(s: &Shown) -> f32 {
        let n = u32::from(s.behind > 0) + u32::from(s.ahead > 0);
        match n {
            0 => 0.0,
            n => n as f32 * MARK + (n - 1) as f32 * MARK_GAP,
        }
    }
}

impl Widget for BranchWidget {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    /// The Branches popup hangs from it (its row, as a click reports
    /// it): a click on it only closes the popup (D-1132).
    fn is_dropdown_button(&self, frame: Rect, anchor: Rect) -> bool {
        let h = height();
        let r = Rect::new(frame.x, frame.y + ((frame.h - h) / 2.0).round(), frame.w, h);
        oxide_ui::kit::same_rect(r, anchor)
    }

    fn style(&self) -> Style {
        // In the title bar's left group, past the window's controls (D-560).
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let Some(s) = &self.shown else {
            return (0.0, 0.0);
        };
        let line = cx.text.shape_line(
            &s.text,
            &[],
            theme::UI_TEXT.get(),
            &ui_style(font()),
            cx.scale,
        );
        let marks = Self::markers_w(s);
        let w = PAD
            + ICON
            + GAP
            + line.width / cx.scale
            + if marks > 0.0 { GAP + marks } else { 0.0 }
            + GAP
            + CHEVRON
            + PAD;
        (w.min(MAX_W).round(), height())
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let s = self.shown.as_ref()?;
        // Over a marker: its own count, as OpenIDEA's titles.
        if let Some(m) = self.markers
            && pos.0 >= m.x
            && pos.0 < m.x + m.w
        {
            let one = MARK + MARK_GAP / 2.0;
            let incoming = s.behind > 0 && (pos.0 < m.x + one || s.ahead == 0);
            return Some(if incoming {
                format!("{} incoming commits", s.behind)
            } else {
                format!("{} outgoing commits", s.ahead)
            });
        }
        Some(s.tooltip.clone())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let Some(shown) = self.shown.clone() else {
            return;
        };
        let b = cx.bounds();
        let s = cx.scale;
        let h = height();
        let r = Rect::new(b.x, b.y + ((b.h - h) / 2.0).round(), b.w, h);
        if self
            .shaped
            .as_ref()
            .is_none_or(|(key, t, _)| *key != (s, font()) || *t != shown.text)
        {
            let line =
                cx.text
                    .shape_line(&shown.text, &[], theme::UI_TEXT.get(), &ui_style(font()), s);
            self.shaped = Some(((s, font()), shown.text.clone(), line));
        }
        let fill = if self.pressed {
            Some(PRESSED)
        } else if self.hover || self.open {
            Some(HOVER)
        } else {
            None
        };
        if let Some(c) = fill {
            cx.scene
                .quad(Quad::fill(r, c.get()).rounded(theme::metrics().toolbar_radius));
        }
        let mid = |size: f32| r.y + ((r.h - size) / 2.0 * s).round() / s;
        let mut x = r.x + PAD;
        let icon = if shown.detached {
            oxide_ui::icons::vcs_commit()
        } else {
            oxide_ui::icons::vcs_branch()
        };
        cx.text
            .paint_icon(cx.scene, icon, (x, mid(ICON)), ICON, MUTED);
        x += ICON + GAP;
        // The name takes what's left once the markers and chevron have
        // theirs (cut at the widget's 280 px).
        let marks = Self::markers_w(&shown);
        let tail = if marks > 0.0 { GAP + marks } else { 0.0 } + GAP + CHEVRON + PAD;
        let room = (r.x + r.w - tail - x).max(0.0);
        if let Some((_, _, line)) = &self.shaped {
            let y = mid(line.height / s);
            cx.scene.push_clip(Rect::new(x, r.y, room, r.h));
            cx.text.paint_line(cx.scene, line, (x, y));
            cx.scene.pop_clip();
            x += (line.width / s).min(room);
        }
        self.markers = None;
        if marks > 0.0 {
            x += GAP;
            self.markers = Some(Rect::new(x, r.y, marks, r.h));
            // Incoming first, then outgoing; their own colours.
            if shown.behind > 0 {
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::vcs_incoming(),
                    (x, mid(MARK)),
                    MARK,
                    1.0,
                );
                x += MARK + MARK_GAP;
            }
            if shown.ahead > 0 {
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::vcs_outgoing(),
                    (x, mid(MARK)),
                    MARK,
                    1.0,
                );
                x += MARK + MARK_GAP;
            }
            x -= MARK_GAP;
        }
        x += GAP;
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::chevron_down(),
            (x, mid(CHEVRON)),
            CHEVRON,
            FAINT,
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.shown.is_none() {
            return false;
        }
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                if !self.hover {
                    self.pressed = false;
                }
                cx.set_needs_display();
                true
            }
            Event::MouseDown { pos, .. } => {
                self.pressed = true;
                cx.set_needs_display();
                let on_markers = self
                    .markers
                    .is_some_and(|m| pos.0 >= m.x && pos.0 < m.x + m.w);
                let b = cx.bounds();
                let h = height();
                let r = Rect::new(b.x, b.y + ((b.h - h) / 2.0).round(), b.w, h);
                self.clicked.set(Some(if on_markers {
                    Click::Markers(r)
                } else {
                    Click::Widget(r)
                }));
                true
            }
            Event::MouseUp { .. } => {
                self.pressed = false;
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { .. } | Event::MouseMoved { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        if let Some(s) = &self.shown {
            cx.node
                .set_label(format!("{} branch: {}", s.system, s.text));
        }
    }

    oxide_ui::impl_as_any!();
}

/// What the widget shows for `b` (OpenIDEA's): the branch, a detached
/// commit, or the operation stopped part way; and its tooltip, one fact
/// a line (IntelliJ's; OpenIDEA's run together on one).
pub fn shown(system: &'static str, b: &oxide_vcs::Branches) -> Shown {
    let head = b.current.clone().or_else(|| b.rebasing.clone());
    let label = b.head_label();
    let text = match b.operation {
        Some(op) => op.title(head.as_deref()),
        None => label.clone(),
    };
    let (upstream, ahead, behind) = b
        .current_ref()
        .map_or((None, 0, 0), |r| (r.upstream.clone(), r.ahead, r.behind));
    let mut lines = vec![match b.operation {
        Some(op) => format!("{system} branch: {label} ({})", op.word()),
        None => format!("{system} branch: {label}"),
    }];
    if let Some(u) = upstream {
        lines.push(format!("Tracking {u}"));
    }
    match (behind, ahead) {
        (0, 0) => {}
        (b, 0) => lines.push(format!("{b} incoming commits")),
        (0, a) => lines.push(format!("{a} outgoing commits")),
        (b, a) => lines.push(format!("{b} incoming, {a} outgoing commits")),
    }
    Shown {
        system,
        text,
        detached: b.current.is_none() && b.head_commit.is_some(),
        behind,
        ahead,
        tooltip: lines.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_vcs::{BranchRef, Operation};

    /// The name, markers and tooltip from the branch's state; a detached
    /// commit; an operation part way (D-317).
    #[test]
    fn shows_the_branch_its_counts_and_operations() {
        let mut b = oxide_vcs::Branches {
            current: Some("main".into()),
            refs: vec![BranchRef {
                name: "main".into(),
                upstream: Some("origin/main".into()),
                ahead: 2,
                behind: 1,
                ..Default::default()
            }],
            head_commit: Some("0123456789abcdef".into()),
            ..Default::default()
        };
        let s = shown("Git", &b);
        assert_eq!(
            (s.text.as_str(), s.detached, s.behind, s.ahead),
            ("main", false, 1, 2)
        );
        assert_eq!(
            s.tooltip,
            "Git branch: main\nTracking origin/main\n1 incoming, 2 outgoing commits"
        );
        b.current = None;
        let s = shown("Git", &b);
        assert_eq!((s.text.as_str(), s.detached), ("01234567", true));
        assert_eq!(s.tooltip, "Git branch: 01234567");
        b.operation = Some(Operation::Rebase);
        b.rebasing = Some("main".into());
        let s = shown("Git", &b);
        assert_eq!(s.text, "Rebasing main");
        assert_eq!(s.tooltip, "Git branch: 01234567 (rebase)");
        b.head_commit = None;
        b.operation = None;
        assert_eq!(shown("Git", &b).text, "No commits");
    }
}
