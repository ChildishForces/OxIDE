//! Language Services (D-123, D-1120), as RustRover's status-bar widget
//! for language servers.
//!
//! - **The button**, beside the background tasks indicator: the icons of
//!   the servers working on the current file, each with a dot for how
//!   it's doing (green ready, amber starting or working, red with a
//!   problem, grey stopped); with none on the file, `{}` and a dot for the
//!   worst state of them all.
//! - **The popup** (a click, or Window ▸ Show Language Services):
//!   "Language Services", then the servers **Running on Current File**
//!   ("No Services" if none) and those **Running on Other Files**, each
//!   its language's icon with its state's dot, and its name and version
//!   (what it's doing after it, when it isn't ready); then **More
//!   Languages…** (Settings ▸ Plugins). The row under the mouse (or chosen
//!   with the arrow keys) is selected and shows its buttons: a red **ⓘ**
//!   when something's wrong (it failed, or stopped by itself lately; its
//!   tooltip says what), **Restart** and **Settings** (its language's
//!   page). The problem button, a click on the row or Enter opens the
//!   server's log in the Language Services tool window
//!   ([`crate::language_services`]).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::{Color, Icon, Quad, Rect};
use oxide_ui::kit::widgets::{Popup, elide, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::analysis::{ServerInfo, ServerState};

/// The popup's width, as RustRover's.
const LIST_W: f32 = 330.0;
const TITLE_H: f32 = 32.0;
const HEADER_H: f32 = 24.0;
const ROW_H: f32 = 26.0;
const SEP_H: f32 = 9.0;
const MORE_H: f32 = 28.0;
/// A row's buttons: their size and the gap between them.
const BUTTON: f32 = 22.0;
const BUTTON_GAP: f32 = 2.0;
/// Text starts here (after the icon).
const TEXT_X: f32 = 34.0;
const INSET: f32 = 6.0;

fn state_color(state: ServerState) -> theme::Token {
    match state {
        ServerState::Ready => theme::SUCCESS,
        ServerState::Starting | ServerState::Working => theme::WARNING,
        ServerState::Failed => theme::ERROR,
        ServerState::Stopped => theme::UI_TEXT_MUTED,
    }
}

/// A server's dot: red whenever it has a problem.
fn dot_color(s: &ServerInfo) -> theme::Token {
    if s.problem.is_some() {
        theme::ERROR
    } else {
        state_color(s.state)
    }
}

/// The worst state among `servers`: what the button's `{}` dot shows.
fn overall(servers: &[ServerInfo]) -> Option<theme::Token> {
    let rank = |s: &ServerInfo| match (s.problem.is_some(), s.state) {
        (true, _) | (_, ServerState::Failed) => 3,
        (_, ServerState::Starting | ServerState::Working) => 2,
        (_, ServerState::Stopped) => 1,
        (_, ServerState::Ready) => 0,
    };
    servers.iter().max_by_key(|s| rank(s)).map(dot_color)
}

/// A dot over an icon's top-right corner, ringed in `ring` (the
/// background) so it reads over the icon: its quads, for [`draw_over`].
fn dot(over: &mut Vec<Quad>, x: f32, y: f32, d: f32, color: Color, ring: Option<Color>) {
    if let Some(ring) = ring {
        let r = Rect::new(x - 1.0, y - 1.0, d + 2.0, d + 2.0);
        over.push(Quad::fill(r, ring).rounded((d + 2.0) / 2.0));
    }
    over.push(Quad::fill(Rect::new(x, y, d, d), color).rounded(d / 2.0));
}

/// Quads that go over icons (dots, the Restart button's square): in a
/// layer of their own, as a layer paints its glyphs, icons among them,
/// over all its quads (`rendering.md` §2.2). One layer for all of them.
fn draw_over(cx: &mut DrawCx, over: Vec<Quad>) {
    if over.is_empty() {
        return;
    }
    cx.scene.push_layer();
    for q in over {
        cx.scene.quad(q);
    }
}

/// What the status-bar button shows.
#[derive(Clone, Default)]
struct Look {
    /// The current file's servers: icon and dot colour.
    current: Vec<(Icon, theme::Token)>,
    /// With none on the file: the `{}` dot.
    overall: Option<theme::Token>,
}

/// The status-bar button.
pub struct ServicesButton {
    look: Look,
    clicked: Rc<Cell<bool>>,
    tooltip: String,
}

const ICON_STEP: f32 = 20.0;

impl Widget for ServicesButton {
    fn style(&self) -> oxide_ui::kit::taffy::Style {
        use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Rect as TRect, Size, Style};
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::auto(),
                height: Dimension::percent(1.0),
            },
            margin: TRect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(10.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _: &mut MeasureCx, _: Option<f32>) -> (f32, f32) {
        let n = self.look.current.len();
        let w = if n == 0 {
            26.0
        } else {
            8.0 + n as f32 * ICON_STEP
        };
        (w, 0.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if cx.is_hovered() {
            let r = Rect::new(b.x, b.y + 2.0, b.w, b.h - 4.0);
            cx.scene.quad(Quad::fill(r, theme::FILL.get()).rounded(4.0));
        }
        // Ringed in the hover's fill; on the bare bar, no ring.
        let ring = cx.is_hovered().then(|| theme::FILL.get());
        if self.look.current.is_empty() {
            let mut style = ui_style(12.0);
            style.family = theme::MONO_FONT.into();
            let line = cx
                .text
                .shape_line("{}", &[], theme::UI_TEXT_SECONDARY.get(), &style, s);
            let x = b.x + (b.w - line.width / s) / 2.0 - 1.0;
            let y = b.y + (b.h - line.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, &line, ((x * s).round() / s, (y * s).round() / s));
            if let Some(c) = self.look.overall {
                let d = 5.0;
                let (x, y) = (b.x + b.w - d - 4.0, b.y + b.h / 2.0 - 7.0);
                let mut over = Vec::new();
                dot(&mut over, x, y, d, c.get(), ring);
                draw_over(cx, over);
            }
            return;
        }
        let y = ((b.y + (b.h - 14.0) / 2.0) * s).round() / s;
        let mut over = Vec::new();
        for (k, (icon, color)) in self.look.current.iter().enumerate() {
            let x = ((b.x + 4.0 + k as f32 * ICON_STEP + 3.0) * s).round() / s;
            cx.text.paint_icon(cx.scene, icon, (x, y), 14.0, 1.0);
            let d = 5.0;
            dot(&mut over, x + 14.0 - d + 1.0, y - 1.0, d, color.get(), ring);
        }
        draw_over(cx, over);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.clicked.set(true);
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn tooltip(&self, _: (f32, f32)) -> Option<String> {
        Some(self.tooltip.clone())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label("Language Services");
        cx.node.set_description(self.tooltip.clone());
    }

    oxide_ui::impl_as_any!();
}

/// What was chosen in the popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Its log, in the Language Services tool window (the problem button,
    /// a click on the row, Enter).
    ShowLog(usize),
    Restart(usize),
    /// Its language's settings.
    Settings(usize),
    /// Settings ▸ Plugins.
    MoreLanguages,
}

/// A row's buttons, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Problem,
    Restart,
    Settings,
}

/// A row of the popup's list.
#[derive(Clone)]
enum Item {
    Title,
    Header(&'static str),
    /// "No Services".
    Empty,
    /// A server: its index among them all.
    Server(usize),
    Separator,
    More,
}

impl Item {
    fn height(&self) -> f32 {
        match self {
            Item::Title => TITLE_H,
            Item::Header(_) => HEADER_H,
            Item::Empty | Item::Server(_) => ROW_H,
            Item::Separator => SEP_H,
            Item::More => MORE_H,
        }
    }

    fn selectable(&self) -> bool {
        matches!(self, Item::Server(_) | Item::More)
    }
}

/// The popup's list (one widget: rows, hover and buttons drawn here).
struct ServerList {
    servers: Vec<ServerInfo>,
    icons: Vec<Icon>,
    items: Vec<Item>,
    selected: Option<usize>,
    /// The selected row's button under the mouse.
    hot: Option<Part>,
    chosen: Rc<RefCell<Option<Choice>>>,
}

impl ServerList {
    fn new(
        servers: Vec<ServerInfo>,
        icons: Vec<Icon>,
        current: &[usize],
        chosen: Rc<RefCell<Option<Choice>>>,
    ) -> Self {
        let mut l = Self {
            servers: Vec::new(),
            icons: Vec::new(),
            items: Vec::new(),
            selected: None,
            hot: None,
            chosen,
        };
        l.set(servers, icons, current);
        l.selected = l.items.iter().position(Item::selectable);
        l
    }

    fn set(&mut self, servers: Vec<ServerInfo>, icons: Vec<Icon>, current: &[usize]) {
        // The selection stays on its server.
        let was = self.selected.and_then(|i| match self.items.get(i) {
            Some(Item::Server(s)) => Some(*s),
            _ => None,
        });
        let mut items = vec![Item::Title, Item::Header("Running on Current File")];
        let on_file: Vec<usize> = current
            .iter()
            .copied()
            .filter(|&i| i < servers.len())
            .collect();
        if on_file.is_empty() {
            items.push(Item::Empty);
        }
        items.extend(on_file.iter().map(|&i| Item::Server(i)));
        let others: Vec<usize> = (0..servers.len())
            .filter(|i| !on_file.contains(i))
            .collect();
        if !others.is_empty() {
            items.push(Item::Separator);
            items.push(Item::Header("Running on Other Files"));
            items.extend(others.into_iter().map(Item::Server));
        }
        items.push(Item::Separator);
        items.push(Item::More);
        self.items = items;
        self.servers = servers;
        self.icons = icons;
        if let Some(s) = was {
            self.selected = self
                .items
                .iter()
                .position(|i| matches!(i, Item::Server(x) if *x == s))
                .or(self.selected.filter(|&i| i < self.items.len()));
        }
    }

    fn height(&self) -> f32 {
        self.items.iter().map(Item::height).sum()
    }

    /// Each item's rect, from the list's top left `(x, y)`.
    fn rects(&self, x: f32, y: f32, w: f32) -> Vec<Rect> {
        let mut top = y;
        self.items
            .iter()
            .map(|i| {
                let r = Rect::new(x, top, w, i.height());
                top += r.h;
                r
            })
            .collect()
    }

    /// The buttons of server `s`'s row (in `row`), right to left.
    fn parts(&self, s: usize, row: Rect) -> Vec<(Part, Rect)> {
        let mut parts = vec![Part::Settings, Part::Restart];
        if self.servers[s].problem.is_some() {
            parts.push(Part::Problem);
        }
        let mut right = row.x + row.w - INSET - 2.0;
        parts
            .into_iter()
            .map(|p| {
                let r = Rect::new(
                    right - BUTTON,
                    row.y + (row.h - BUTTON) / 2.0,
                    BUTTON,
                    BUTTON,
                );
                right -= BUTTON + BUTTON_GAP;
                (p, r)
            })
            .collect()
    }

    /// The item and button at `pos`, for `bounds`.
    fn hit(&self, bounds: Rect, pos: (f32, f32)) -> Option<(usize, Option<Part>)> {
        let rects = self.rects(bounds.x, bounds.y, bounds.w);
        let i = rects.iter().position(|r| inside(r, pos))?;
        if !self.items[i].selectable() {
            return None;
        }
        let part = match self.items[i] {
            Item::Server(s) => self
                .parts(s, rects[i])
                .into_iter()
                .find(|(_, r)| inside(r, pos))
                .map(|(p, _)| p),
            _ => None,
        };
        Some((i, part))
    }

    fn choose(&self, item: usize, part: Option<Part>) {
        let choice = match (&self.items[item], part) {
            (Item::Server(s), Some(Part::Restart)) => Choice::Restart(*s),
            (Item::Server(s), Some(Part::Settings)) => Choice::Settings(*s),
            (Item::Server(s), _) => Choice::ShowLog(*s),
            (Item::More, _) => Choice::MoreLanguages,
            _ => return,
        };
        *self.chosen.borrow_mut() = Some(choice);
    }

    fn step(&mut self, down: bool) {
        let n = self.items.len();
        let mut i = self.selected.unwrap_or(if down { n - 1 } else { 0 });
        for _ in 0..n {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
            if self.items[i].selectable() {
                self.selected = Some(i);
                self.hot = None;
                return;
            }
        }
    }
}

impl Widget for ServerList {
    fn measure(&mut self, _: &mut MeasureCx, _: Option<f32>) -> (f32, f32) {
        (LIST_W, self.height())
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let snap = |v: f32| (v * s).round() / s;
        let rects = self.rects(b.x, b.y, b.w);
        let mut over = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let r = rects[i];
            if !cx.scene.shows(r) {
                continue;
            }
            let selected = self.selected == Some(i);
            let text_y = |h: f32| snap(r.y + (r.h - h) / 2.0);
            match item {
                Item::Title => {
                    let mut st = ui_style(13.0);
                    st.weight = 600.0;
                    let line =
                        cx.text
                            .shape_line("Language Services", &[], theme::UI_TEXT.get(), &st, s);
                    let x = snap(r.x + (r.w - line.width / s) / 2.0);
                    cx.text
                        .paint_line(cx.scene, &line, (x, text_y(line.height / s)));
                }
                Item::Header(h) => {
                    let mut st = ui_style(12.0);
                    st.weight = 600.0;
                    let line = cx
                        .text
                        .shape_line(h, &[], theme::UI_TEXT_SECONDARY.get(), &st, s);
                    cx.text.paint_line(
                        cx.scene,
                        &line,
                        (snap(r.x + INSET + 6.0), text_y(line.height / s)),
                    );
                }
                Item::Empty => {
                    let line = cx.text.shape_line(
                        "No Services",
                        &[],
                        theme::UI_TEXT_MUTED.get(),
                        &ui_style(13.0),
                        s,
                    );
                    cx.text.paint_line(
                        cx.scene,
                        &line,
                        (snap(r.x + INSET + TEXT_X - 6.0), text_y(line.height / s)),
                    );
                }
                Item::Separator => {
                    let y = snap(r.y + r.h / 2.0);
                    cx.scene.quad(Quad::fill(
                        Rect::new(r.x + INSET, y, r.w - 2.0 * INSET, 1.0 / s),
                        theme::SEPARATOR.get(),
                    ));
                }
                Item::More => {
                    if selected {
                        let hl = Rect::new(
                            r.x + INSET - 4.0,
                            r.y + 1.0,
                            r.w - 2.0 * INSET + 8.0,
                            r.h - 2.0,
                        );
                        cx.scene
                            .quad(Quad::fill(hl, theme::SELECTION.get()).rounded(4.0));
                    }
                    let line = cx.text.shape_line(
                        "More Languages…",
                        &[],
                        theme::UI_TEXT.get(),
                        &ui_style(13.0),
                        s,
                    );
                    cx.text.paint_line(
                        cx.scene,
                        &line,
                        (snap(r.x + INSET + TEXT_X - 6.0), text_y(line.height / s)),
                    );
                }
                Item::Server(k) => {
                    let server = &self.servers[*k];
                    let bg = if selected {
                        let hl = Rect::new(
                            r.x + INSET - 4.0,
                            r.y + 1.0,
                            r.w - 2.0 * INSET + 8.0,
                            r.h - 2.0,
                        );
                        cx.scene
                            .quad(Quad::fill(hl, theme::SELECTION.get()).rounded(4.0));
                        theme::SELECTION.get()
                    } else {
                        theme::POPUP.get()
                    };
                    let ix = snap(r.x + INSET + 6.0);
                    let iy = snap(r.y + (r.h - 16.0) / 2.0);
                    cx.text
                        .paint_icon(cx.scene, &self.icons[*k], (ix, iy), 16.0, 1.0);
                    dot(
                        &mut over,
                        ix + 11.0,
                        iy - 1.0,
                        6.0,
                        dot_color(server).get(),
                        Some(bg),
                    );
                    // Its name, then what it's doing unless it's ready.
                    let parts = if selected {
                        self.parts(*k, r)
                    } else {
                        Vec::new()
                    };
                    let right = parts
                        .last()
                        .map_or(r.x + r.w - INSET - 6.0, |(_, p)| p.x - 6.0);
                    let x = snap(r.x + INSET + TEXT_X - 6.0);
                    let room = (right - x).max(0.0);
                    let st = ui_style(13.0);
                    let name = cx
                        .text
                        .shape_line(&server.name, &[], theme::UI_TEXT.get(), &st, s);
                    let name = if name.width / s > room {
                        elide(
                            cx.text,
                            &server.name,
                            room,
                            theme::UI_TEXT.get(),
                            false,
                            &st,
                            s,
                        )
                    } else {
                        name
                    };
                    let nw = name.width / s;
                    cx.text
                        .paint_line(cx.scene, &name, (x, text_y(name.height / s)));
                    if server.state != ServerState::Ready && room - nw > 40.0 {
                        let color = if selected {
                            theme::UI_TEXT.get().with_alpha(0.7)
                        } else {
                            theme::UI_TEXT_SECONDARY.get()
                        };
                        let detail = elide(
                            cx.text,
                            &server.detail,
                            room - nw - 8.0,
                            color,
                            false,
                            &st,
                            s,
                        );
                        let detail = if cx.text.shape_line(&server.detail, &[], color, &st, s).width
                            / s
                            <= room - nw - 8.0
                        {
                            cx.text.shape_line(&server.detail, &[], color, &st, s)
                        } else {
                            detail
                        };
                        cx.text.paint_line(
                            cx.scene,
                            &detail,
                            (snap(x + nw + 8.0), text_y(detail.height / s)),
                        );
                    }
                    for (p, pr) in parts {
                        if self.hot == Some(p) {
                            cx.scene
                                .quad(Quad::fill(pr, theme::FILL_HOVER.get()).rounded(4.0));
                        }
                        let icon = match p {
                            Part::Problem => oxide_ui::icons::status_error(),
                            Part::Restart => oxide_ui::icons::run_restart(),
                            Part::Settings => oxide_ui::icons::general_settings(),
                        };
                        let (ox, oy) = (snap(pr.x + 3.0), snap(pr.y + 3.0));
                        cx.text.paint_icon(cx.scene, icon, (ox, oy), 16.0, 1.0);
                        if p == Part::Restart {
                            // RustRover's: a red square on the arrow (stop,
                            // then start).
                            let q = Rect::new(snap(ox + 10.0), snap(oy + 10.0), 6.0, 6.0);
                            over.push(
                                Quad::fill(
                                    Rect::new(q.x - 1.0, q.y - 1.0, q.w + 2.0, q.h + 2.0),
                                    bg,
                                )
                                .rounded(2.0),
                            );
                            over.push(Quad::fill(q, theme::ERROR.get()).rounded(1.5));
                        }
                    }
                }
            }
        }
        draw_over(cx, over);
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        match event {
            Event::MouseMoved { pos } => {
                if let Some((i, part)) = self.hit(b, *pos)
                    && (self.selected != Some(i) || self.hot != part)
                {
                    self.selected = Some(i);
                    self.hot = part;
                    cx.set_needs_display();
                } else if self.hit(b, *pos).is_none() && self.hot.is_some() {
                    self.hot = None;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hot.take().is_some() {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some((i, part)) = self.hit(b, *pos) {
                    self.choose(i, part);
                }
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::MOVE_DOWN || *action == actions::MOVE_UP {
            self.step(*action == actions::MOVE_DOWN);
            cx.set_needs_display();
            return true;
        }
        if *action == actions::INSERT_NEWLINE {
            if let Some(i) = self.selected {
                self.choose(i, None);
            }
            return true;
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN
            || *action == actions::MOVE_UP
            || *action == actions::INSERT_NEWLINE
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        // Bounds aren't known here: the hot button is what the mouse is
        // over (set by its moves).
        let _ = pos;
        let s = match self.selected.and_then(|i| self.items.get(i)) {
            Some(Item::Server(s)) => *s,
            _ => return None,
        };
        let server = &self.servers[s];
        Some(match self.hot {
            Some(Part::Problem) => format!(
                "{}. Click the error icon for its log: what it said and how it stopped.",
                server.problem.as_deref().unwrap_or_default()
            ),
            Some(Part::Restart) => "Restart".into(),
            Some(Part::Settings) => "Settings".into(),
            None => format!(
                "{}: {}\n{}",
                server.name,
                server.detail,
                crate::services::shown(&server.root)
            ),
        })
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Language Services");
    }

    oxide_ui::impl_as_any!();
}

fn inside(r: &Rect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// `path` for display: the home folder as `~`.
pub fn shown(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

/// The button, its popup and what they show.
pub struct Services {
    pub button: WidgetId,
    clicked: Rc<Cell<bool>>,
    chosen: Rc<RefCell<Option<Choice>>>,
    /// The open popup and its list.
    popup: Option<(WidgetId, WidgetId)>,
    shown: Vec<ServerInfo>,
    current: Vec<usize>,
    icons: Vec<Icon>,
}

impl Services {
    /// Add the (hidden) button to the status bar.
    pub fn new(tree: &mut WidgetTree, status_bar: WidgetId) -> Self {
        let clicked = Rc::new(Cell::new(false));
        let button = tree.add_child(
            status_bar,
            ServicesButton {
                look: Look::default(),
                clicked: clicked.clone(),
                tooltip: String::new(),
            },
        );
        tree.set_hidden(button, true);
        Self {
            button,
            clicked,
            chosen: Rc::default(),
            popup: None,
            shown: Vec::new(),
            current: Vec::new(),
            icons: Vec::new(),
        }
    }

    pub fn has_servers(&self) -> bool {
        !self.shown.is_empty()
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Open or close the popup on the next `sync` (as a click does).
    pub fn toggle(&self) {
        self.clicked.set(true);
    }

    /// Show `servers`, of which `current` work on the current file, each
    /// with its icon (asked only when they change); open or close the
    /// popup on a click. Returns what was chosen in it.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        servers: Vec<ServerInfo>,
        current: Vec<usize>,
        icon: impl Fn(&ServerInfo) -> Icon,
    ) -> Option<Choice> {
        let dismissed = self.popup.is_some_and(|(p, _)| !tree.is_overlay(p));
        if dismissed {
            self.popup = None;
        }
        if servers != self.shown || current != self.current {
            if servers.is_empty() != self.shown.is_empty() {
                tree.set_hidden(self.button, servers.is_empty());
            }
            if servers.len() != self.icons.len()
                || servers
                    .iter()
                    .zip(&self.shown)
                    .any(|(a, b)| a.extensions != b.extensions || a.icon != b.icon)
            {
                self.icons = servers.iter().map(&icon).collect();
            }
            let look = Look {
                current: current
                    .iter()
                    .filter_map(|&i| Some((self.icons.get(i)?.clone(), dot_color(servers.get(i)?))))
                    .collect(),
                overall: overall(&servers),
            };
            let tooltip = tooltip(&servers, &current);
            // Measured again (its width follows the icons).
            if let Some(b) = tree.get_mut::<ServicesButton>(self.button) {
                b.look = look;
                b.tooltip = tooltip;
            }
            self.shown = servers;
            self.current = current;
            if let Some((_, list)) = self.popup
                && let Some(l) = tree.get_mut::<ServerList>(list)
            {
                l.set(self.shown.clone(), self.icons.clone(), &self.current);
            }
        }
        if self.clicked.take() && !dismissed {
            if let Some((p, _)) = self.popup.take() {
                tree.close_overlay(p);
            } else if !self.shown.is_empty() {
                self.open(tree);
            }
        }
        let chosen = self.chosen.borrow_mut().take();
        if chosen.is_some()
            && let Some((p, _)) = self.popup.take()
        {
            tree.close_overlay(p);
        }
        chosen
    }

    fn open(&mut self, tree: &mut WidgetTree) {
        let at = tree.frame(self.button);
        // Right-aligned with the button.
        let w = LIST_W + 12.0;
        let anchor = Rect::new(at.x + at.w - w, at.y, w, 0.0);
        let popup = tree.show_overlay(
            Popup { padding: 6.0 },
            anchor,
            OverlayOptions {
                placement: Placement::Above,
                gap: 4.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let list = tree.add_child(
            popup,
            ServerList::new(
                self.shown.clone(),
                self.icons.clone(),
                &self.current,
                self.chosen.clone(),
            ),
        );
        tree.set_focus(Some(list));
        self.popup = Some((popup, list));
    }
}

/// The button's tooltip: the current file's servers and how they are.
fn tooltip(servers: &[ServerInfo], current: &[usize]) -> String {
    let on: Vec<String> = current
        .iter()
        .filter_map(|&i| servers.get(i))
        .map(|s| match &s.problem {
            Some(p) => p.clone(),
            None => format!("{}: {}", s.name, s.detail),
        })
        .collect();
    if on.is_empty() {
        "Language Services: none on this file".into()
    } else {
        format!("Language Services\n{}", on.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_ui::kit::widgets::Panel;

    fn server(state: ServerState) -> ServerInfo {
        ServerInfo {
            name: "server".into(),
            root: "/p".into(),
            state,
            detail: "Ready".into(),
            command: "server".into(),
            language: "x",
            extensions: vec!["x"],
            icon: None,
            problem: (state == ServerState::Failed).then(|| "server: not found".into()),
            log: oxide_lsp::ServerLog::new(),
        }
    }

    fn icon(_: &ServerInfo) -> Icon {
        oxide_ui::icons::general_settings().clone()
    }

    #[test]
    fn the_button_shows_the_files_servers_and_the_popup_chooses() {
        let mut tree = WidgetTree::new();
        let bar = tree.add(Panel::new(oxide_ui::kit::taffy::Style::default()));
        tree.set_root(bar);
        let mut sv = Services::new(&mut tree, bar);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(tree.is_hidden(sv.button));
        let two = || vec![server(ServerState::Ready), server(ServerState::Failed)];
        sv.sync(&mut tree, two(), Vec::new(), icon);
        assert!(!tree.is_hidden(sv.button));
        let look = |tree: &mut WidgetTree, sv: &Services| {
            let b = tree.get_mut_quiet::<ServicesButton>(sv.button).unwrap();
            (b.look.current.len(), b.look.overall)
        };
        // None on the file: `{}`, red for the failed one.
        assert_eq!(look(&mut tree, &sv), (0, Some(theme::ERROR)));
        // One on the file: its icon.
        sv.sync(&mut tree, two(), vec![0], icon);
        assert_eq!(look(&mut tree, &sv).0, 1);
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert_eq!(tree.frame(sv.button).w, 28.0);

        sv.toggle();
        sv.sync(&mut tree, two(), vec![0], icon);
        assert!(sv.is_open());
        let (_, list) = sv.popup.unwrap();
        let items = |tree: &mut WidgetTree, list: WidgetId| {
            let l = tree.get_mut_quiet::<ServerList>(list).unwrap();
            l.items
                .iter()
                .map(|i| match i {
                    Item::Title => "title".to_string(),
                    Item::Header(h) => h.to_string(),
                    Item::Empty => "none".into(),
                    Item::Server(s) => format!("server {s}"),
                    Item::Separator => "-".into(),
                    Item::More => "more".into(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            items(&mut tree, list),
            [
                "title",
                "Running on Current File",
                "server 0",
                "-",
                "Running on Other Files",
                "server 1",
                "-",
                "more"
            ]
        );
        // The first server is selected; down goes to the next, past the
        // headings; Enter shows its log and closes the popup.
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(
            sv.sync(&mut tree, two(), vec![0], icon),
            Some(Choice::ShowLog(1))
        );
        assert!(!sv.is_open());
        // The failed one's row has a problem button; Restart reported once.
        sv.toggle();
        sv.sync(&mut tree, two(), vec![], icon);
        let (_, list) = sv.popup.unwrap();
        assert_eq!(items(&mut tree, list)[2], "none");
        let l2 = tree.get_mut_quiet::<ServerList>(list).unwrap();
        let row = Rect::new(0.0, 0.0, LIST_W, ROW_H);
        let parts: Vec<Part> = l2.parts(1, row).into_iter().map(|p| p.0).collect();
        assert_eq!(parts, [Part::Settings, Part::Restart, Part::Problem]);
        assert_eq!(l2.parts(0, row).len(), 2);
        *sv.chosen.borrow_mut() = Some(Choice::Restart(1));
        assert_eq!(
            sv.sync(&mut tree, two(), vec![], icon),
            Some(Choice::Restart(1))
        );
        assert_eq!(sv.sync(&mut tree, two(), vec![], icon), None);
    }
}
