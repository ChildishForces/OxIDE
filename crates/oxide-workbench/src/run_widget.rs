//! The title bar's run widget (ADR 0010, D-170), IntelliJ's New UI: the
//! selected run configuration (its type's icon, its name, a chevron) opens
//! the configurations' dropdown; for a configuration with destinations,
//! where it runs (ADR 0016: My Mac, a simulator) opens their dropdown;
//! then Run, Debug, and Stop while something runs. Contributed actions
//! placed on the main toolbar come first, as icon buttons (D-1797089937).
//! The workbench handles the clicks (`take_clicks`).

use std::cell::RefCell;
use std::rc::Rc;

use oxide_render::{Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Position, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget};
use oxide_ui::theme;

/// A click on the widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// The configuration: open the dropdown below this rect.
    Choose(Rect),
    /// Its destination: open their dropdown below this rect.
    Destination(Rect),
    Run,
    Debug,
    Stop,
    /// A contributed action's button, by its index.
    Extra(usize),
}

/// A contributed action's button: its icon, its title (the tooltip and
/// the accessible name), and whether it's enabled.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarAction {
    pub icon: Icon,
    pub title: String,
    pub enabled: bool,
}

/// What a run popup's row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// Make it the title bar's configuration.
    Select(String),
    Run(String),
    Debug(String),
    /// A ▶'s: run or debug its configuration (made if new).
    RunMarker(crate::profile::RunMarker),
    DebugMarker(crate::profile::RunMarker),
    /// Run a ▶'s configuration with coverage (S14).
    CoverageMarker(crate::profile::RunMarker),
    /// Keep a temporary configuration.
    Save(String),
    /// Open Edit Configurations.
    Edit,
    /// Run the selected configuration at this destination (its value).
    Destination(String),
}

/// Between the parts.
const PART_GAP: f32 = 4.0;
/// The chooser's insets, left and right (`MainToolbar.Dropdown`'s 10 and
/// 6, D-188).
const PAD: (f32, f32) = (10.0, 6.0);
/// The configuration's own icon and the chevron (16 px).
const ICON: f32 = 16.0;
const GAP: f32 = 6.0;

/// The widget's height and its buttons' width (`RunWidget.toolbarHeight`,
/// `actionButtonWidth`: 30, compact 26; D-188).
fn h() -> f32 {
    theme::metrics().run_widget
}

/// The buttons' icons: the header's size (20, compact 16).
fn action_icon() -> f32 {
    theme::metrics().toolbar_icon
}

/// The configuration's name: 13 px, one less in compact mode
/// (`configurationSelectorFontSizeOffset.compact`).
fn font() -> f32 {
    if theme::compact() { 12.0 } else { 13.0 }
}

/// The parts, left to right.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Extra(usize),
    Choose,
    Destination,
    Run,
    Debug,
    Stop,
}

pub struct RunWidget {
    /// The selected configuration's name (`None`: none yet) and icon.
    name: Option<String>,
    icon: Option<Icon>,
    /// The selected configuration runs: Run is Rerun, on green
    /// (RustRover's).
    running: bool,
    /// Something runs: Stop shows, on red.
    stoppable: bool,
    /// The selected configuration can be debugged.
    debuggable: bool,
    hover: Option<Part>,
    /// The name, shaped at (scale, font size).
    shaped: Option<((f32, f32), String, ShapedLine)>,
    /// The chooser's width (measured with the text).
    choose_w: f32,
    /// The selected configuration's destination, if its type has them;
    /// shaped at (scale, font size); its width.
    destination: Option<String>,
    dest_shaped: Option<((f32, f32), String, ShapedLine)>,
    dest_w: f32,
    /// Contributed actions' buttons, before the rest.
    extras: Vec<ToolbarAction>,
    /// Where it was drawn (window px), for tooltips.
    bounds: Rect,
    clicks: Rc<RefCell<Vec<Click>>>,
}

impl RunWidget {
    pub fn new(clicks: Rc<RefCell<Vec<Click>>>) -> Self {
        Self {
            name: None,
            icon: None,
            running: false,
            stoppable: false,
            debuggable: false,
            hover: None,
            shaped: None,
            choose_w: 0.0,
            destination: None,
            dest_shaped: None,
            dest_w: 0.0,
            extras: Vec::new(),
            bounds: Rect::default(),
            clicks,
        }
    }

    /// The contributed actions' buttons now.
    pub fn extras(&self) -> &[ToolbarAction] {
        &self.extras
    }

    /// Show these buttons (reach it through `tree.get_mut`: its width
    /// may change).
    pub fn set_extras(&mut self, extras: Vec<ToolbarAction>) {
        self.extras = extras;
        if self
            .hover
            .is_some_and(|p| matches!(p, Part::Extra(i) if i >= self.extras.len()))
        {
            self.hover = None;
        }
    }

    /// Show this configuration and state; returns whether anything changed
    /// (re-measure and repaint it then).
    pub fn set(
        &mut self,
        name: Option<String>,
        icon: Option<Icon>,
        running: bool,
        stoppable: bool,
        debuggable: bool,
    ) -> bool {
        let same_icon = match (&self.icon, &icon) {
            (Some(a), Some(b)) => std::ptr::eq(a, b) || a == b,
            (None, None) => true,
            _ => false,
        };
        if self.name == name
            && same_icon
            && self.running == running
            && self.stoppable == stoppable
            && self.debuggable == debuggable
        {
            return false;
        }
        self.name = name;
        self.icon = icon;
        self.running = running;
        self.stoppable = stoppable;
        self.debuggable = debuggable;
        true
    }

    /// Show where it runs (`None`: its type has no destinations); returns
    /// whether that changed (re-measure and repaint it then).
    pub fn set_destination(&mut self, destination: Option<String>) -> bool {
        if self.destination == destination {
            return false;
        }
        self.destination = destination;
        true
    }

    fn label(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| "Run Configurations".into())
    }

    /// Each part: where it was drawn and its name (for keyboard focus,
    /// D-915).
    pub fn items(&self) -> Vec<(Rect, String)> {
        self.rects(self.bounds)
            .into_iter()
            .map(|(p, r)| {
                let name = match p {
                    Part::Extra(i) => self.extras[i].title.clone(),
                    Part::Choose => format!("Run configuration: {}", self.label()),
                    Part::Destination => format!(
                        "Run on: {}",
                        self.destination.as_deref().unwrap_or_default()
                    ),
                    Part::Run if self.running => "Rerun".into(),
                    Part::Run => "Run".into(),
                    Part::Debug => "Debug".into(),
                    Part::Stop => "Stop".into(),
                };
                (r, name)
            })
            .collect()
    }

    fn parts(&self) -> Vec<Part> {
        let mut v: Vec<Part> = (0..self.extras.len()).map(Part::Extra).collect();
        v.push(Part::Choose);
        if self.destination.is_some() {
            v.push(Part::Destination);
        }
        v.extend([Part::Run, Part::Debug]);
        if self.stoppable {
            v.push(Part::Stop);
        }
        v
    }

    /// Each part's rect within `b`.
    fn rects(&self, b: Rect) -> Vec<(Part, Rect)> {
        let (h, y) = (h(), b.y + (b.h - h()) / 2.0);
        let mut x = b.x;
        self.parts()
            .into_iter()
            .map(|p| {
                let w = match p {
                    Part::Choose => self.choose_w,
                    Part::Destination => self.dest_w,
                    _ => h,
                };
                let r = Rect::new(x, y, w, h);
                x += w + PART_GAP;
                (p, r)
            })
            .collect()
    }

    fn at(&self, b: Rect, pos: (f32, f32)) -> Option<(Part, Rect)> {
        self.rects(b)
            .into_iter()
            .find(|(_, r)| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h)
    }

    fn width(&self) -> f32 {
        let b = Rect::new(0.0, 0.0, 0.0, h());
        self.rects(b).last().map_or(0.0, |(_, r)| r.x + r.w)
    }
}

impl Widget for RunWidget {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
        self.dest_shaped = None;
    }

    /// The configurations' and destinations' lists hang from their parts:
    /// a click on the part only closes its open list (D-1132).
    fn is_dropdown_button(&self, _frame: Rect, anchor: Rect) -> bool {
        self.rects(self.bounds).iter().any(|(p, r)| {
            matches!(p, Part::Choose | Part::Destination) && oxide_ui::kit::same_rect(*r, anchor)
        })
    }

    fn style(&self) -> Style {
        // Right-aligned over the title bar, whatever else is in its row.
        Style {
            position: Position::Absolute,
            inset: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::auto(),
                // Left of the gear (D-327).
                right: LengthPercentageAuto::length(
                    crate::gear::right() + crate::gear::size() + crate::gear::GAP,
                ),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let label = self.label();
        let line = cx.text.shape_line(
            &label,
            &[],
            theme::UI_TEXT.get(),
            &ui_style(font()),
            cx.scale,
        );
        let icon = if self.icon.is_some() { ICON + GAP } else { 0.0 };
        self.choose_w = (PAD.0 + icon + line.width / cx.scale + GAP + 12.0 + PAD.1).round();
        self.dest_w = match &self.destination {
            Some(d) => {
                let line =
                    cx.text
                        .shape_line(d, &[], theme::UI_TEXT.get(), &ui_style(font()), cx.scale);
                (PAD.0 + line.width / cx.scale + GAP + 12.0 + PAD.1).round()
            }
            None => 0.0,
        };
        (self.width(), h())
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let name = self.name.as_deref().unwrap_or("");
        let part = self.at(self.bounds, pos)?.0;
        Some(match part {
            Part::Extra(i) => self.extras[i].title.clone(),
            Part::Choose => "Run/Debug Configurations".into(),
            Part::Destination => "Run Destination".into(),
            Part::Run if name.is_empty() => "Run  ⌃R".into(),
            Part::Run if self.running => format!("Rerun '{name}'  ⌃R"),
            Part::Run => format!("Run '{name}'  ⌃R"),
            Part::Debug if name.is_empty() => "Debug  ⌃D".into(),
            Part::Debug => format!("Debug '{name}'  ⌃D"),
            Part::Stop => "Stop  ⌘F2".into(),
        })
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        let label = self.label();
        if self
            .shaped
            .as_ref()
            .is_none_or(|(key, l, _)| *key != (s, font()) || *l != label)
        {
            let color = if self.name.is_some() {
                theme::UI_TEXT
            } else {
                theme::TEXT_MUTED
            };
            let line = cx
                .text
                .shape_line(&label, &[], color.get(), &ui_style(font()), s);
            self.shaped = Some(((s, font()), label, line));
        }
        if let Some(d) = &self.destination
            && self
                .dest_shaped
                .as_ref()
                .is_none_or(|(key, l, _)| *key != (s, font()) || l != d)
        {
            let line = cx
                .text
                .shape_line(d, &[], theme::UI_TEXT.get(), &ui_style(font()), s);
            self.dest_shaped = Some(((s, font()), d.clone(), line));
        }
        let radius = theme::metrics().toolbar_radius;
        for (part, r) in self.rects(b) {
            // Rerun and Stop while running are filled buttons, green and
            // red (lighter when hovered), their icons white.
            let fill = match part {
                Part::Run if self.running => Some(if self.hover == Some(part) {
                    oxide_ui::theme::RUN_GREEN
                } else {
                    oxide_ui::theme::RUN_GREEN_PRESSED
                }),
                Part::Stop => Some(if self.hover == Some(part) {
                    oxide_ui::theme::RUN_RED
                } else {
                    oxide_ui::theme::RUN_RED_PRESSED
                }),
                _ => None,
            };
            let disabled = matches!(part, Part::Extra(i) if !self.extras[i].enabled);
            if let Some(c) = fill {
                let f = Rect::new(r.x + 1.0, r.y, r.w - 2.0, r.h);
                cx.scene.quad(Quad::fill(f, c.get()).rounded(radius));
            } else if self.hover == Some(part) && !disabled {
                cx.scene
                    .quad(Quad::fill(r, oxide_ui::theme::ICON_HOVER.get()).rounded(radius));
            }
            let size = action_icon();
            let icon_at = |r: Rect| {
                let at = |v: f32| (v * s).round() / s;
                (at(r.x + (r.w - size) / 2.0), at(r.y + (r.h - size) / 2.0))
            };
            match part {
                Part::Extra(i) => {
                    let o = if disabled { 0.4 } else { 1.0 };
                    cx.text
                        .paint_icon(cx.scene, &self.extras[i].icon, icon_at(r), size, o);
                }
                Part::Choose => {
                    let mut x = r.x + PAD.0;
                    if let Some(icon) = &self.icon {
                        cx.text.paint_icon(
                            cx.scene,
                            icon,
                            (x, r.y + (r.h - ICON) / 2.0),
                            ICON,
                            1.0,
                        );
                        x += ICON + GAP;
                    }
                    if let Some((_, _, line)) = &self.shaped {
                        let y = r.y + ((r.h - line.height / s) / 2.0 * s).round() / s;
                        cx.text.paint_line(cx.scene, line, (x, y));
                        x += line.width / s + GAP;
                    }
                    cx.text.paint_icon(
                        cx.scene,
                        oxide_ui::icons::chevron_down(),
                        (x - 2.0, r.y + (r.h - ICON) / 2.0),
                        ICON,
                        0.8,
                    );
                }
                Part::Destination => {
                    let mut x = r.x + PAD.0;
                    if let Some((_, _, line)) = &self.dest_shaped {
                        let y = r.y + ((r.h - line.height / s) / 2.0 * s).round() / s;
                        cx.text.paint_line(cx.scene, line, (x, y));
                        x += line.width / s + GAP;
                    }
                    cx.text.paint_icon(
                        cx.scene,
                        oxide_ui::icons::chevron_down(),
                        (x - 2.0, r.y + (r.h - ICON) / 2.0),
                        ICON,
                        0.8,
                    );
                }
                Part::Run if self.running => {
                    cx.text.paint_icon(
                        cx.scene,
                        oxide_ui::icons::run_rerun_on_fill(),
                        icon_at(r),
                        size,
                        1.0,
                    );
                }
                Part::Run => {
                    let o = if self.name.is_some() { 1.0 } else { 0.4 };
                    cx.text
                        .paint_icon(cx.scene, oxide_ui::icons::run_run(), icon_at(r), size, o);
                }
                Part::Debug => {
                    let o = if self.debuggable { 1.0 } else { 0.4 };
                    cx.text
                        .paint_icon(cx.scene, oxide_ui::icons::run_debug(), icon_at(r), size, o);
                }
                Part::Stop => {
                    cx.text.paint_icon(
                        cx.scene,
                        oxide_ui::icons::run_stop_on_fill(),
                        icon_at(r),
                        size,
                        1.0,
                    );
                }
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                let h = self.at(b, *pos).map(|p| p.0);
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
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some((part, r)) = self.at(b, *pos) {
                    if matches!(part, Part::Extra(i) if !self.extras[i].enabled) {
                        return true;
                    }
                    self.clicks.borrow_mut().push(match part {
                        Part::Extra(i) => Click::Extra(i),
                        Part::Choose => Click::Choose(r),
                        Part::Destination => Click::Destination(r),
                        Part::Run => Click::Run,
                        Part::Debug => Click::Debug,
                        Part::Stop => Click::Stop,
                    });
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Toolbar);
        cx.node
            .set_label(format!("Run configuration: {}", self.label()));
    }

    oxide_ui::impl_as_any!();
}
