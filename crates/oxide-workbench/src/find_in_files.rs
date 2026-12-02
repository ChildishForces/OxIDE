//! Find in Files (⌘⇧F) and Replace in Files (⌘⇧R), IntelliJ's popup
//! (D-116, D-191):
//!
//! - a header: the title, the count, a file mask and a pin;
//! - the query in a search field, with recent searches, Match Case, Words
//!   and Regex (and, to replace, the replacement with Preserve Case);
//! - the scope: In Project, Directory, or a scope (Open Files, Current
//!   File);
//! - the matches, one a row (the line, the match highlighted, the file and
//!   line on the right), and a preview of the selected one's file, its
//!   matches highlighted;
//! - Open in Find Window (⌘⏎), and Replace and Replace All.
//!
//! Searching runs on a background thread as you type; a newer search
//! cancels an older one. Open editors' text is searched, not the disk's.
//! ↑ and ↓ in the field move through the matches; Enter opens the
//! selected one (the popup stays when pinned); Escape closes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use oxide_editor::EditorView;
use oxide_render::{Quad, Rect, ShapedLine, TextStyle};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Button, IconBar, Label, Panel, PopUpButton, Popup, PopupItem, PopupList, Scrollbars,
    SearchField, TextField, Toggle, draw_framed_popup, scrollbars, ui_style,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, WinId, WindowFrame, WindowSpec, actions,
};
use oxide_ui::theme;

use crate::find::Query;
use crate::usages::Usage;

/// ⌘⏎ in the popup: the matches in the Find tool window.
pub const OPEN_IN_FIND_WINDOW: Action = Action::new("find.openInFindWindow");

/// The most matches listed.
const MAX_MATCHES: usize = 5_000;
/// Files bigger than this are skipped (generated or data files).
const MAX_FILE: u64 = 2 * 1024 * 1024;
/// A result row, and the most of a line it shows around its match.
const ROW: f32 = 22.0;
const EXCERPT: usize = 160;
/// The popup's size (IntelliJ's default is about this), less if the
/// window is small.
const WIDTH: f32 = 680.0;
const HEIGHT: f32 = 560.0;
/// The most recent searches kept.
const HISTORY: usize = 20;
/// A match in a row (IntelliJ's search result highlight).
const MATCH_BG: oxide_ui::theme::Token = oxide_ui::theme::FIND_MATCH;

/// Where to look.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Scope {
    #[default]
    Project,
    /// A folder (absolute or under the project) and everything in it.
    Directory(String),
    OpenFiles,
    CurrentFile,
    /// A predefined or named scope (D-735): the files it holds.
    Named(crate::scopes::Matcher),
}

/// Where in the code a match may be (IntelliJ's search context, D-199).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Context {
    #[default]
    Anywhere,
    InComments,
    InStrings,
    ExceptComments,
    ExceptStrings,
    ExceptCommentsAndStrings,
}

const CONTEXTS: [(Context, &str); 6] = [
    (Context::Anywhere, "Anywhere"),
    (Context::InComments, "In Comments"),
    (Context::InStrings, "In String Literals"),
    (Context::ExceptComments, "Except Comments"),
    (Context::ExceptStrings, "Except String Literals"),
    (
        Context::ExceptCommentsAndStrings,
        "Except Comments and String Literals",
    ),
];

/// What a stretch of code is, as the syntax sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Code,
    Comment,
    String,
}

impl Context {
    /// Does a match in `r` count?
    pub fn allows(self, r: Region) -> bool {
        match self {
            Context::Anywhere => true,
            Context::InComments => r == Region::Comment,
            Context::InStrings => r == Region::String,
            Context::ExceptComments => r != Region::Comment,
            Context::ExceptStrings => r != Region::String,
            Context::ExceptCommentsAndStrings => r == Region::Code,
        }
    }
}

/// A file's comments and strings: per line, byte ranges and what they
/// are (the rest is code). From the syntax layer, on the search threads.
pub type Classifier = Arc<dyn Fn(&Path, &str) -> Regions + Send + Sync>;

/// Per line, its comments' and strings' byte ranges.
pub type Regions = Vec<Vec<(Range<usize>, Region)>>;

/// A search: what, in which files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub query: Query,
    pub context: Context,
    /// Comma-separated file name patterns (`*.rs, !*_test.rs`), if on.
    pub mask: Option<String>,
    pub scope: Scope,
}

/// A match: its place (line, UTF-16 columns) and the line around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub line: u32,
    pub start: u32,
    pub end: u32,
    /// Part of the line (leading blanks dropped), and the match in it
    /// (bytes).
    pub text: String,
    pub in_text: Range<usize>,
}

impl Hit {
    fn usage(&self) -> Usage {
        Usage {
            path: self.path.clone(),
            line: self.line,
            start: self.start,
            end: self.end,
        }
    }
}

/// What the popup asks of its owner (set by its widgets, handled each
/// frame).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Open,
    FindWindow,
    Replace,
    ReplaceAll,
    Close,
    History(Rect),
    Filter(Rect),
}

/// The popup's state, shared with its widgets.
#[derive(Default)]
struct Shared {
    search: Search,
    mask_on: bool,
    mask: String,
    /// The scope tab (In Project, Directory, Scope), the folder, and the
    /// scope chosen under Scope (Open Files, Current File).
    tab: usize,
    dir: String,
    scope: usize,
    /// The scopes under Scope after Open Files and Current File: the
    /// predefined ones and the project's (D-735).
    named: Vec<crate::scopes::Matcher>,
    replacing: bool,
    replacement: String,
    preserve_case: bool,
    pinned: bool,
    /// Open in Find Window makes a new tab (else it replaces the
    /// current one), as IntelliJ's checkbox.
    new_tab: bool,
    hits: Vec<Hit>,
    /// Bumped whenever `hits` is replaced (not just added to): the list
    /// shapes its rows again.
    generation: u64,
    selected: usize,
    /// The list should bring the selected row into view.
    reveal: bool,
    requests: Vec<Request>,
}

impl Shared {
    /// The search the controls describe now.
    fn current(&self) -> Search {
        let scope = match self.tab {
            1 => Scope::Directory(self.dir.clone()),
            2 if self.scope == 1 => Scope::CurrentFile,
            2 if self.scope >= 2 => self
                .named
                .get(self.scope - 2)
                .cloned()
                .map_or(Scope::OpenFiles, Scope::Named),
            2 => Scope::OpenFiles,
            _ => Scope::Project,
        };
        Search {
            query: self.search.query.clone(),
            context: self.search.context,
            mask: (self.mask_on && !self.mask.trim().is_empty()).then(|| self.mask.clone()),
            scope,
        }
    }

    /// A new search's matches, in place of the list.
    fn replace(&mut self, hits: Vec<Hit>) {
        self.hits = hits;
        self.selected = 0;
        self.reveal = true;
        self.generation += 1;
    }

    fn select(&mut self, i: usize) {
        if !self.hits.is_empty() {
            self.selected = i.min(self.hits.len() - 1);
            self.reveal = true;
        }
    }
}

/// The popup's body: a column of fixed size. ↑ ↓ (and pages) from the
/// field move through the matches, Enter opens one, ⌘⏎ shows them all in
/// the Find window, Escape closes.
struct FifBox {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for FifBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            // Inside its 1 px edge.
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(1.0),
                right: LengthPercentage::length(1.0),
                top: LengthPercentage::length(1.0),
                bottom: LengthPercentage::length(1.0),
            },
            ..Default::default()
        }
    }

    /// A popup window's look: its shadow, corners and double edge.
    fn draw(&mut self, cx: &mut DrawCx) {
        draw_framed_popup(cx.scene, cx.bounds());
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let mut s = self.shared.borrow_mut();
        let page = 8;
        let request = if *action == actions::INSERT_NEWLINE {
            Some(Request::Open)
        } else if *action == OPEN_IN_FIND_WINDOW {
            Some(Request::FindWindow)
        } else if *action == actions::CANCEL {
            Some(Request::Close)
        } else {
            let at = s.selected;
            let to = if *action == actions::MOVE_DOWN {
                at + 1
            } else if *action == actions::MOVE_UP {
                at.saturating_sub(1)
            } else if *action == actions::PAGE_DOWN {
                at + page
            } else if *action == actions::PAGE_UP {
                at.saturating_sub(page)
            } else {
                return false;
            };
            s.select(to);
            None
        };
        if let Some(r) = request {
            s.requests.push(r);
        }
        // Wake a frame: the owner moves the preview and repaints the list.
        cx.set_needs_display_in(Rect::new(cx.bounds().x, cx.bounds().y, 1.0, 1.0));
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::INSERT_NEWLINE,
            actions::CANCEL,
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::PAGE_DOWN,
            actions::PAGE_UP,
            OPEN_IN_FIND_WINDOW,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Search);
        cx.node.set_label(if self.shared.borrow().replacing {
            "Replace in Files"
        } else {
            "Find in Files"
        });
    }

    oxide_ui::impl_as_any!();
}

/// A row that moves its window when dragged (IntelliJ's popup header):
/// presses its controls don't take land here.
struct DragArea {
    style: Style,
}

impl Widget for DragArea {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                // The system moves the window until the button's up.
                if let Some(w) = cx.window() {
                    let _ = w.drag_window();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TitleBar);
    }

    oxide_ui::impl_as_any!();
}

/// In Project | Directory | Scope: segmented tabs, the chosen one on a
/// lighter square.
struct ScopeTabs {
    shared: Rc<RefCell<Shared>>,
    /// Each tab's rect (set by draw).
    rects: Vec<Rect>,
    hover: Option<usize>,
}

const TABS: [&str; 3] = ["In Project", "Directory", "Scope"];

impl Widget for ScopeTabs {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(250.0),
                height: Dimension::length(24.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(13.0);
        let chosen = self.shared.borrow().tab;
        let mut x = b.x;
        self.rects.clear();
        for (i, title) in TABS.iter().enumerate() {
            let l = cx
                .text
                .shape_line(title, &[], theme::UI_TEXT.get(), &style, s);
            let r = Rect::new(x, b.y, l.width / s + 14.0, b.h);
            if i == chosen {
                cx.scene
                    .quad(Quad::fill(r, oxide_ui::theme::FILL_STRONG.get()).rounded(4.0));
            } else if self.hover == Some(i) {
                cx.scene
                    .quad(Quad::fill(r, oxide_ui::theme::ROW_HOVER.get()).rounded(4.0));
            }
            let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &l, (x + 7.0, y));
            self.rects.push(r);
            x += r.w + 2.0;
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let at = |rects: &[Rect], p: (f32, f32)| {
            rects
                .iter()
                .position(|r| p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h)
        };
        match event {
            Event::MouseMoved { pos } => {
                let h = at(&self.rects, *pos);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                self.hover = None;
                cx.set_needs_display();
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = at(&self.rects, *pos) {
                    self.shared.borrow_mut().tab = i;
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::TabList);
        cx.node.set_label("Scope");
    }

    oxide_ui::impl_as_any!();
}

/// The matches: a row each, the line (its match highlighted) and the
/// file and line number on the right; virtualized, with a scrollbar.
struct ResultList {
    shared: Rc<RefCell<Shared>>,
    scroll: f32,
    bars: Scrollbars,
    bounds: Rect,
    /// Shaped rows by index, at a scale (cleared when the hits change).
    shaped: HashMap<usize, (ShapedLine, ShapedLine)>,
    /// The scale, hits' generation and count they were shaped for.
    shaped_for: (f32, u64, usize),
}

impl ResultList {
    fn geometry(&self, rows: usize) -> scrollbars::Geometry {
        scrollbars::Geometry {
            view: self.bounds,
            content: (self.bounds.w, rows as f32 * ROW),
            offset: (0.0, self.scroll),
        }
    }

    fn max_scroll(&self, rows: usize) -> f32 {
        (rows as f32 * ROW - self.bounds.h).max(0.0)
    }

    fn row_at(&self, y: f32) -> usize {
        ((y - self.bounds.y + self.scroll) / ROW).max(0.0) as usize
    }
}

impl Widget for ResultList {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.clear();
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(0.0),
            },
            flex_grow: 2.0,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        let mut sh = self.shared.borrow_mut();
        let n = sh.hits.len();
        let key = (s, sh.generation, n);
        if self.shaped_for != key {
            // New hits only add rows: keep the shaped ones unless the
            // scale changed or the list was replaced.
            if (self.shaped_for.0, self.shaped_for.1) != (key.0, key.1) {
                self.shaped.clear();
            }
            self.shaped_for = key;
        }
        if sh.reveal {
            sh.reveal = false;
            let top = sh.selected as f32 * ROW;
            if top < self.scroll {
                self.scroll = top;
            } else if top + ROW > self.scroll + b.h {
                self.scroll = top + ROW - b.h;
            }
        }
        self.scroll = ((self.scroll.clamp(0.0, self.max_scroll(n))) * s).round() / s;
        cx.scene.push_clip(b);
        let mono = TextStyle {
            family: theme::MONO_FONT.into(),
            size: 13.0,
            line_height: 1.2,
            cell_grid: false,
            weight: 400.0,
            ligatures: true,
        };
        let detail_style = ui_style(12.0);
        let first = (self.scroll / ROW) as usize;
        let last = (((self.scroll + b.h) / ROW).ceil() as usize + 1).min(n);
        for i in first..last {
            let hit = &sh.hits[i];
            let y = b.y + i as f32 * ROW - self.scroll;
            let selected = i == sh.selected;
            let row = Rect::new(b.x + 4.0, y, b.w - 8.0, ROW);
            if selected {
                cx.scene
                    .quad(Quad::fill(row, theme::SELECTION.get()).rounded(4.0));
            }
            let (line, detail) = self.shaped.entry(i).or_insert_with(|| {
                let line = cx
                    .text
                    .shape_line(&hit.text, &[], theme::UI_TEXT.get(), &mono, s);
                let name = hit
                    .path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let detail = cx.text.shape_line(
                    &format!("{name} {}", hit.line + 1),
                    &[],
                    theme::UI_TEXT_SECONDARY.get(),
                    &detail_style,
                    s,
                );
                (line, detail)
            });
            let dw = detail.width / s;
            let dx = row.x + row.w - 8.0 - dw;
            let snap = |v: f32| (v * s).round() / s;
            cx.scene
                .push_clip(Rect::new(row.x, y, (dx - 12.0 - row.x).max(0.0), ROW));
            // The match on its highlight.
            let (x0, x1) = (
                line.x_for_byte(hit.in_text.start) / s,
                line.x_for_byte(hit.in_text.end) / s,
            );
            cx.scene.quad(
                Quad::fill(
                    Rect::new(row.x + 8.0 + x0, y + 3.0, x1 - x0, ROW - 6.0),
                    MATCH_BG.get(),
                )
                .rounded(2.0),
            );
            cx.text.paint_line(
                cx.scene,
                line,
                (row.x + 8.0, snap(y + (ROW - line.height / s) / 2.0)),
            );
            cx.scene.pop_clip();
            cx.text.paint_line(
                cx.scene,
                detail,
                (dx, snap(y + (ROW - detail.height / s) / 2.0)),
            );
        }
        if n == 0 {
            // IntelliJ's words: before a query, and when nothing matched.
            let empty = if sh.search.query.text.is_empty() {
                "Type search query to find in files"
            } else {
                "Nothing found"
            };
            let l = cx
                .text
                .shape_line(empty, &[], theme::TEXT_MUTED.get(), &ui_style(13.0), s);
            cx.text.paint_line(
                cx.scene,
                &l,
                (b.x + (b.w - l.width / s) / 2.0, b.y + b.h / 2.0 - 8.0),
            );
        }
        cx.scene.pop_clip();
        let g = self.geometry(n);
        self.bars.draw(cx.scene, &g);
        // Gone after a while (D-240): repaint then.
        if let Some(at) = self.bars.v_hides_at(&g) {
            cx.set_needs_display_in_at(self.bounds, at);
        }
    }

    fn claims(&self, pos: (f32, f32)) -> bool {
        self.bars
            .hit(&self.geometry(self.shared.borrow().hits.len()), pos)
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        let n = self.shared.borrow().hits.len();
        let g = self.geometry(n);
        match event {
            Event::Scroll { dy, .. } => {
                let to = (self.scroll + dy).clamp(0.0, self.max_scroll(n));
                if to != self.scroll {
                    self.scroll = to;
                    self.bars.wake_v();
                    cx.set_needs_display();
                }
                true
            }
            // Near the right edge: the bar shows (D-240).
            Event::MouseMoved { pos }
                if self.max_scroll(n) > 0.0
                    && pos.0
                        >= self.bounds.x + self.bounds.w
                            - 2.0 * oxide_ui::kit::widgets::scrollbars::BAR
                    && self.bars.v_track(&g).is_none() =>
            {
                self.bars.wake_v();
                cx.set_needs_display();
                false
            }
            Event::MouseDown { pos, .. } if self.bars.hit(&g, *pos) => {
                if let Some((_, y)) = self.bars.press(&g, *pos) {
                    self.scroll = y;
                }
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } if self.bars.dragging() => {
                if let Some((_, y)) = self.bars.drag(&g, *pos) {
                    self.scroll = y;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } if self.bars.release() => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown {
                pos, click_count, ..
            } => {
                let i = self.row_at(pos.1);
                let mut s = self.shared.borrow_mut();
                if i < s.hits.len() {
                    s.selected = i;
                    if *click_count == 2 {
                        s.requests.push(Request::Open);
                    }
                }
                cx.set_needs_display();
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Matches");
    }

    oxide_ui::impl_as_any!();
}

/// Where a popup's or dialog's choice lands.
type Chosen = Rc<std::cell::Cell<Option<usize>>>;

/// The popup's widgets the owner updates.
struct Ui {
    /// Its window (ADR 0013).
    window: WinId,
    /// The pin and filter buttons, Open in Find Window, and what they
    /// last showed (pinned, filtered, enabled).
    pin: WidgetId,
    filter: WidgetId,
    open_button: WidgetId,
    shown: (bool, bool, bool),
    /// The search context menu, and what was chosen in it.
    filter_menu: Option<(WidgetId, Chosen)>,
    status: WidgetId,
    field: WidgetId,
    list: WidgetId,
    /// Under the tabs: the folder field (Directory) or the scope's pop-up.
    dir_field: WidgetId,
    scope_button: WidgetId,
    tabs_shown: usize,
    preview_box: WidgetId,
    preview_name: WidgetId,
    preview_dir: WidgetId,
    preview: Option<(WidgetId, PathBuf)>,
    /// The hit the preview shows.
    previewed: Option<Hit>,
    /// The recent searches' popup and what was chosen in it.
    history: Option<(WidgetId, Chosen)>,
    /// Replace All's confirmation, and the edit it would make.
    confirm: Option<(WidgetId, Chosen, oxide_lsp::WorkspaceEdit)>,
}

/// A search in flight: its results come in batches; setting `cancel`
/// stops it.
struct Job {
    rx: Receiver<Batch>,
    cancel: Arc<AtomicBool>,
}

enum Batch {
    Found(Vec<Hit>),
    Done { files: usize },
}

/// What the popup needs from the workbench each frame.
pub struct Ctx<'a> {
    pub root: &'a Path,
    /// The project's files (None while they're being listed).
    pub files: &'a dyn Fn() -> Option<Vec<PathBuf>>,
    /// Open editors' text, by path.
    /// Open editors' text (it may be newer than the disk): snapshots, so
    /// handing them over each frame copies nothing (D-208).
    pub open: &'a HashMap<PathBuf, ropey::Rope>,
    /// The active editor's file.
    pub current: Option<PathBuf>,
    /// A read-only editor showing `text` (`path`'s), coloured.
    pub preview: &'a dyn Fn(&Path, &str) -> EditorView,
    /// The project's trigram index, once there is one (ADR 0012).
    pub index: Option<oxide_index::Handle>,
    /// What's comment and string in a file, for the search context.
    pub classify: Option<Classifier>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
pub struct FindInFiles {
    shared: Rc<RefCell<Shared>>,
    ui: Option<Ui>,
    job: Option<Job>,
    /// The search being (or last) run.
    searched: Option<Search>,
    /// The running search's first matches replace the list (until then,
    /// the last search's stay).
    fresh: bool,
    /// What's comment and string in a file (the search context, D-199).
    classify: Option<Classifier>,
    status: String,
    history: Vec<String>,
    /// Where its window was last (screen, logical px), remembered per
    /// project (ADR 0013).
    frame: Option<Rect>,
}

/// What the workbench should do after a frame.
pub enum Outcome {
    None,
    /// Open a match (path, line, UTF-16 column).
    Navigate(PathBuf, u32, u32),
    /// Show these in the Find tool window, titled; in a new tab or the
    /// current one.
    /// The query's text, the matches, a new tab, and the search (to run
    /// again from the Find window, D-236).
    FindWindow(String, Vec<Usage>, bool, Search),
    /// Apply this edit (replacing), then search again.
    Edit(oxide_lsp::WorkspaceEdit),
}

impl FindInFiles {
    /// Where its window was last, to remember with the project.
    pub fn frame(&self) -> Option<Rect> {
        self.frame
    }

    pub fn set_frame(&mut self, frame: Option<Rect>) {
        self.frame = frame;
    }

    /// The popup is open or a search is running.
    /// The preview's editor and the file it shows, if one does.
    pub fn preview(&self) -> Option<(WidgetId, &Path)> {
        let (e, p) = self.ui.as_ref()?.preview.as_ref()?;
        Some((*e, p.as_path()))
    }

    /// The popup's window, while it's open (its preview lives in that
    /// window's tree, not the IDE's).
    pub fn window(&self) -> Option<WinId> {
        self.ui.as_ref().map(|u| u.window)
    }

    pub fn busy(&self) -> bool {
        self.ui.is_some() || self.job.is_some()
    }

    /// Search in `dir` next time it opens (Find in Files on a folder in
    /// the Project view, D-733): the Directory tab, that folder.
    pub fn set_directory(&mut self, dir: &str) {
        let mut s = self.shared.borrow_mut();
        s.tab = 1;
        s.dir = dir.to_string();
    }

    /// The scopes offered under Scope (D-735), predefined and named, as
    /// they are now; Open Files and Current File come first, so those
    /// two are left out here.
    pub fn set_scopes(&mut self, scopes: Vec<crate::scopes::Matcher>) {
        let mut s = self.shared.borrow_mut();
        let was = s
            .scope
            .checked_sub(2)
            .and_then(|i| s.named.get(i))
            .map(|m| m.name.clone());
        s.named = scopes
            .into_iter()
            .filter(|m| {
                m.name != crate::scopes::OPEN_FILES && m.name != crate::scopes::CURRENT_FILE
            })
            .collect();
        // The scope chosen before, by name, if it's still there.
        if let Some(name) = was {
            s.scope = s
                .named
                .iter()
                .position(|m| m.name == name)
                .map_or(0, |i| i + 2);
        }
    }

    /// Search in scope `name` next time it opens (D-735), if offered.
    #[cfg(test)]
    pub fn choose_scope(&mut self, name: &str) {
        let mut s = self.shared.borrow_mut();
        if let Some(i) = s.named.iter().position(|m| m.name == name) {
            s.tab = 2;
            s.scope = i + 2;
        }
    }

    /// The search the popup's controls describe now (tests).
    #[cfg(test)]
    pub fn current_for_tests(&self) -> Search {
        self.shared.borrow().current()
    }

    /// ⌘⇧F / ⌘⇧R: the popup, in a window of its own (ADR 0013) where it
    /// was last, else centred near the top of the IDE's, seeded with
    /// `seed` (the selection).
    pub fn open(
        &mut self,
        main: &mut WidgetTree,
        window: (f32, f32),
        seed: Option<String>,
        replacing: bool,
    ) {
        self.close(main);
        {
            let mut s = self.shared.borrow_mut();
            if let Some(seed) = seed.filter(|s| !s.is_empty() && !s.contains('\n')) {
                s.search.query.text = seed;
            }
            s.replacing = replacing;
            s.requests.clear();
        }
        // The window is just the popup (its shadow is the system's,
        // D-201).
        let frame = self.frame.unwrap_or_else(|| {
            let w = WIDTH.min(window.0 - 40.0).max(360.0);
            let h = HEIGHT.min(window.1 - 120.0).max(320.0);
            let top = ((window.1 - h) / 2.0 - 40.0).max(48.0);
            let (ox, oy) = main.screen_origin();
            Rect::new(ox + ((window.0 - w) / 2.0).max(0.0), oy + top, w, h)
        });
        let title = if replacing {
            "Replace in Files"
        } else {
            "Find in Files"
        };
        let min = (420.0, 320.0);
        let win = main.open_window(
            WindowSpec {
                title: title.into(),
                frame,
                min_size: min,
                style: Default::default(),
            },
            WindowFrame::new(0.0, min),
        );
        let tree = main.window_tree(win).expect("just opened");
        let root = tree.root().expect("its root");
        let body = tree.add_child(
            root,
            FifBox {
                shared: self.shared.clone(),
            },
        );
        let sh = self.shared.clone();
        let row = |gap: f32, pad: (f32, f32), height: Option<f32>| Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            flex_shrink: 0.0,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(gap),
                height: LengthPercentage::length(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(pad.0),
                right: LengthPercentage::length(pad.0),
                top: LengthPercentage::length(pad.1),
                bottom: LengthPercentage::length(pad.1),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: height.map_or(Dimension::auto(), Dimension::length),
            },
            ..Default::default()
        };
        let grow = || {
            Panel::new(Style {
                flex_grow: 1.0,
                ..Default::default()
            })
        };

        // The header: title and count; file mask; pin.
        // The header moves the window (dragging anywhere not a control).
        let header = tree.add_child(
            body,
            DragArea {
                style: row(8.0, (12.0, 0.0), Some(40.0)),
            },
        );
        tree.add_child(
            header,
            Label::new(if replacing {
                "Replace in Files"
            } else {
                "Find in Files"
            })
            .size(13.0)
            .bold()
            .color(theme::UI_TEXT),
        );
        let status = tree.add_child(
            header,
            Label::new(self.status.clone())
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        );
        tree.add_child(header, grow());
        let (mask_on, mask) = {
            let s = sh.borrow();
            (s.mask_on, s.mask.clone())
        };
        let s1 = sh.clone();
        tree.add_child(
            header,
            Toggle::new("File mask:", mask_on).on_change(move |_, v| s1.borrow_mut().mask_on = v),
        );
        let s2 = sh.clone();
        let mut mask_field = TextField::new("*.rs").width(110.0).on_change(move |_, t| {
            let mut s = s2.borrow_mut();
            s.mask = t.to_string();
            // Typing a mask turns it on, as IntelliJ's.
            s.mask_on = !t.trim().is_empty();
        });
        mask_field.set_text(mask);
        tree.add_child(header, mask_field);
        // The search context (a menu), and the pin.
        let (s3, s3b) = (sh.clone(), sh.clone());
        let mut filter = IconBar::new(vec![(
            oxide_ui::icons::general_filter().clone(),
            "Search Context".into(),
        )])
        .on_click(move |cx, _| {
            let b = cx.bounds();
            s3b.borrow_mut().requests.push(Request::Filter(b));
        });
        let _ = filter.set_on(0, sh.borrow().search.context != Context::Anywhere);
        let filter = tree.add_child(header, filter);
        let mut pin = IconBar::new(vec![(
            oxide_ui::icons::general_pin().clone(),
            "Pin Window".into(),
        )])
        .on_click(move |_, _| {
            let mut s = s3.borrow_mut();
            s.pinned = !s.pinned;
        });
        let _ = pin.set_on(0, sh.borrow().pinned);
        let pin = tree.add_child(header, pin);

        // The query, and the replacement.
        let fields = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(0.0),
                    height: LengthPercentage::length(6.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentage::length(10.0),
                    right: LengthPercentage::length(10.0),
                    top: LengthPercentage::length(0.0),
                    bottom: LengthPercentage::length(4.0),
                },
                ..Default::default()
            }),
        );
        let q = sh.borrow().search.query.clone();
        let (s4, s5, s6) = (sh.clone(), sh.clone(), sh.clone());
        let mut field = SearchField::new("Search")
            .leading(
                oxide_ui::icons::inline_search_history().clone(),
                move |_, r| s6.borrow_mut().requests.push(Request::History(r)),
            )
            .toggle(
                oxide_ui::icons::inline_match_case().clone(),
                "Match Case",
                q.case,
            )
            .toggle(oxide_ui::icons::inline_words().clone(), "Words", q.words)
            .toggle(oxide_ui::icons::inline_regex().clone(), "Regex", q.regex)
            .on_change(move |_, t| s4.borrow_mut().search.query.text = t.to_string())
            .on_toggle(move |_, i, on| {
                let q = &mut s5.borrow_mut().search.query;
                match i {
                    0 => q.case = on,
                    1 => q.words = on,
                    _ => q.regex = on,
                }
            });
        field.set_text(q.text.clone());
        let field = tree.add_child(fields, field);
        if replacing {
            let (s7, s8) = (sh.clone(), sh.clone());
            let (text, preserve) = {
                let s = sh.borrow();
                (s.replacement.clone(), s.preserve_case)
            };
            let mut r = SearchField::new("Replace")
                .toggle(
                    oxide_ui::icons::inline_preserve_case().clone(),
                    "Preserve Case",
                    preserve,
                )
                .on_change(move |_, t| s7.borrow_mut().replacement = t.to_string())
                .on_toggle(move |_, _, on| s8.borrow_mut().preserve_case = on);
            r.set_text(text);
            tree.add_child(fields, r);
        }

        // The scope.
        let scope_row = tree.add_child(body, Panel::new(row(8.0, (10.0, 4.0), Some(36.0))));
        tree.add_child(
            scope_row,
            ScopeTabs {
                shared: sh.clone(),
                rects: Vec::new(),
                hover: None,
            },
        );
        let s9 = sh.clone();
        let mut dir_field = TextField::new("Directory").on_change(move |_, t| {
            s9.borrow_mut().dir = t.to_string();
        });
        dir_field.set_text(sh.borrow().dir.clone());
        let dir_field = tree.add_child(scope_row, dir_field.width(300.0));
        let s10 = sh.clone();
        let scope_button = tree.add_child(
            scope_row,
            PopUpButton::new(
                ["Open Files".to_string(), "Current File".to_string()]
                    .into_iter()
                    .chain(sh.borrow().named.iter().map(|m| m.name.clone()))
                    .collect(),
                sh.borrow().scope,
            )
            .on_change(move |_, i| s10.borrow_mut().scope = i),
        );

        // The matches.
        let list = tree.add_child(
            body,
            ResultList {
                shared: sh.clone(),
                scroll: 0.0,
                bars: Scrollbars::new(false, true),
                bounds: Rect::default(),
                shaped: HashMap::new(),
                shaped_for: (0.0, 0, 0),
            },
        );

        // The preview: a hairline, the file's name and folder (on the
        // popup's background), then its text (on the editor's).
        tree.add_child(
            body,
            Panel::new(Style {
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(1.0),
                },
                ..Default::default()
            })
            .background(theme::BORDER),
        );
        let preview_head = tree.add_child(body, Panel::new(row(8.0, (12.0, 0.0), Some(30.0))));
        let preview_name = tree.add_child(
            preview_head,
            Label::new("").size(13.0).color(theme::UI_TEXT),
        );
        let preview_dir = tree.add_child(
            preview_head,
            Label::new("").size(12.0).color(theme::UI_TEXT_SECONDARY),
        );
        let preview_box = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 3.0,
                flex_basis: Dimension::length(0.0),
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .background(theme::BG)
            .clipping(),
        );

        // The footer.
        let footer = tree.add_child(body, Panel::new(row(8.0, (12.0, 0.0), Some(44.0))));
        let s14 = sh.clone();
        tree.add_child(
            footer,
            Toggle::new("Open results in new tab", sh.borrow().new_tab)
                .on_change(move |_, v| s14.borrow_mut().new_tab = v),
        );
        tree.add_child(footer, grow());
        tree.add_child(
            footer,
            Label::new("⌘⏎").size(12.0).color(theme::UI_TEXT_SECONDARY),
        );
        let s11 = sh.clone();
        let open_button = tree.add_child(
            footer,
            Button::new("Open in Find Window")
                .on_click(move |_| s11.borrow_mut().requests.push(Request::FindWindow)),
        );
        if replacing {
            let (s12, s13) = (sh.clone(), sh.clone());
            tree.add_child(
                footer,
                Button::new("Replace")
                    .on_click(move |_| s12.borrow_mut().requests.push(Request::Replace)),
            );
            tree.add_child(
                footer,
                Button::new("Replace All")
                    .default_button()
                    .on_click(move |_| s13.borrow_mut().requests.push(Request::ReplaceAll)),
            );
        }

        tree.set_focus(Some(field));
        self.ui = Some(Ui {
            window: win,
            pin,
            filter,
            open_button,
            shown: (false, false, true),
            filter_menu: None,
            status,
            field,
            list,
            dir_field,
            scope_button,
            tabs_shown: usize::MAX,
            preview_box,
            preview_name,
            preview_dir,
            preview: None,
            previewed: None,
            history: None,
            confirm: None,
        });
        // Search afresh (the files may have changed).
        self.searched = None;
    }

    /// Close its window (the history popup and a confirmation go with
    /// it), remembering where it was.
    fn close(&mut self, main: &mut WidgetTree) {
        if let Some(ui) = self.ui.take() {
            if let Some(w) = main.window(ui.window) {
                self.frame = Some(w.frame);
            }
            main.close_window(ui.window);
        }
        let text = self.shared.borrow().search.query.text.clone();
        self.remember(text);
    }

    /// Keep `text` as the most recent search.
    fn remember(&mut self, text: String) {
        // Not blank ones: they'd show as an empty row.
        if text.trim().is_empty() {
            return;
        }
        self.history.retain(|t| *t != text);
        self.history.insert(0, text);
        self.history.truncate(HISTORY);
    }

    /// The files `search` looks in.
    fn files(search: &Search, ctx: &Ctx) -> Result<Vec<PathBuf>, String> {
        let open: Vec<PathBuf> = ctx.open.keys().cloned().collect();
        files_for(search, ctx.root, ctx.files, &open, ctx.current.clone())
    }
}

/// The files `search` looks in: the project's (`project`, `None` while
/// they're being listed), the open ones, the current one, or a folder's;
/// then its mask.
pub fn files_for(
    search: &Search,
    root: &Path,
    project: &dyn Fn() -> Option<Vec<PathBuf>>,
    open: &[PathBuf],
    current: Option<PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    {
        let open = || {
            let mut v = open.to_vec();
            v.sort();
            v
        };
        let files = match &search.scope {
            Scope::Project => project().ok_or("Indexing…")?,
            Scope::OpenFiles => open(),
            Scope::CurrentFile => current.iter().cloned().collect(),
            Scope::Named(m) => project()
                .ok_or("Indexing…")?
                .into_iter()
                .filter(|p| {
                    p.strip_prefix(root)
                        .is_ok_and(|r| m.matches(&r.to_string_lossy().replace('\\', "/")))
                })
                .collect(),
            Scope::Directory(dir) => {
                let dir = dir.trim();
                if dir.is_empty() {
                    return Err("Choose a directory".into());
                }
                let dir = Path::new(dir);
                let dir = if dir.is_absolute() {
                    dir.to_path_buf()
                } else {
                    root.join(dir)
                };
                if !dir.is_dir() {
                    return Err("No such directory".into());
                }
                let mut v: Vec<PathBuf> = project()
                    .ok_or("Indexing…")?
                    .into_iter()
                    .filter(|p| p.starts_with(&dir))
                    .collect();
                // A folder outside the project: walk it.
                if !dir.starts_with(root) {
                    v = walk(&dir);
                }
                v
            }
        };
        Ok(match &search.mask {
            Some(mask) => {
                let m = Mask::new(mask);
                files
                    .into_iter()
                    .filter(|p| {
                        p.file_name()
                            .is_some_and(|n| m.matches(&n.to_string_lossy()))
                    })
                    .collect()
            }
            None => files,
        })
    }
}

/// Search `files` for `search`'s query in its context, all at once (the
/// Find window's Rerun, D-236, on a worker): open editors' text where
/// `open` has it, the disk's otherwise; at most `MAX_MATCHES`.
pub fn rerun_search(
    search: &Search,
    files: &[PathBuf],
    open: &HashMap<PathBuf, ropey::Rope>,
    classify: Option<&Classifier>,
) -> Vec<Usage> {
    let Ok(re) = search.query.regex() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for path in files {
        let Some(text) = text_of(path, open) else {
            continue;
        };
        let mut regions: Option<Regions> = None;
        for (n, line) in text.lines().enumerate() {
            for m in re.find_iter(line).filter(|m| !m.is_empty()) {
                if search.context != Context::Anywhere {
                    let r = regions
                        .get_or_insert_with(|| classify.map_or_else(Vec::new, |c| c(path, &text)));
                    let region = r
                        .get(n)
                        .and_then(|spans| spans.iter().find(|(rg, _)| rg.contains(&m.start())))
                        .map_or(Region::Code, |(_, k)| *k);
                    if !search.context.allows(region) {
                        continue;
                    }
                }
                out.push(hit(path, n as u32, line, m.range()).usage());
                if out.len() >= MAX_MATCHES {
                    return out;
                }
            }
        }
    }
    out
}

impl FindInFiles {
    /// Start searching `files` for `query` (`open` holds open editors'
    /// text). With an index, only the files it says can match are read
    /// (ADR 0012); open editors' text is always searched. Files are read
    /// on every core. `wake` is called when a batch is ready.
    fn start(
        &mut self,
        query: Query,
        files: Vec<PathBuf>,
        open: HashMap<PathBuf, ropey::Rope>,
        index: Option<oxide_index::Handle>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
        if query.text.is_empty() {
            self.shared.borrow_mut().replace(Vec::new());
            self.status = String::new();
            return;
        }
        // A bad pattern keeps what was found (the field turns red).
        let re = match query.regex() {
            Ok(re) => re,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        // The last search's matches stay until this one's first arrive
        // (or it finds none), so the list doesn't blink empty as you type.
        self.fresh = true;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        // The search context: matches only in (or not in) comments and
        // strings, as the file's syntax says.
        let context = self.shared.borrow().search.context;
        let classify = self.classify.clone();
        let _ = std::thread::Builder::new()
            .name("find-in-files".into())
            .spawn(move || {
                // Narrow by the index (whole words: by the text itself).
                let plan = oxide_index::plan(&query.text, query.regex, query.case);
                let files = match index.and_then(|h| h.candidates(&plan)) {
                    Some(Some(c)) => {
                        let can: std::collections::HashSet<PathBuf> = c.into_iter().collect();
                        files
                            .into_iter()
                            .filter(|f| can.contains(f) || open.contains_key(f))
                            .collect()
                    }
                    _ => files,
                };
                let next = AtomicUsize::new(0);
                let total = AtomicUsize::new(0);
                let files_hit = AtomicUsize::new(0);
                let threads = std::thread::available_parallelism()
                    .map_or(4, |n| n.get())
                    .min(files.len().div_ceil(8))
                    .max(1);
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        let (tx, wake) = (tx.clone(), wake.clone());
                        let (files, open, re, stop) = (&files, &open, &re, &stop);
                        let classify = classify.clone();
                        let (next, total, files_hit) = (&next, &total, &files_hit);
                        s.spawn(move || {
                            let mut found = Vec::new();
                            loop {
                                if stop.load(Ordering::Relaxed)
                                    || total.load(Ordering::Relaxed) >= MAX_MATCHES
                                {
                                    break;
                                }
                                let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed))
                                else {
                                    break;
                                };
                                let Some(text) = text_of(path, open) else {
                                    continue;
                                };
                                let before = found.len();
                                // Classified once, at its first match.
                                let mut regions: Option<Regions> = None;
                                'lines: for (n, line) in text.lines().enumerate() {
                                    for m in re.find_iter(line).filter(|m| !m.is_empty()) {
                                        if context != Context::Anywhere {
                                            let r = regions.get_or_insert_with(|| {
                                                classify
                                                    .as_ref()
                                                    .map_or_else(Vec::new, |c| c(path, &text))
                                            });
                                            let region = r
                                                .get(n)
                                                .and_then(|spans| {
                                                    spans
                                                        .iter()
                                                        .find(|(rg, _)| rg.contains(&m.start()))
                                                })
                                                .map_or(Region::Code, |(_, k)| *k);
                                            if !context.allows(region) {
                                                continue;
                                            }
                                        }
                                        if total.fetch_add(1, Ordering::Relaxed) >= MAX_MATCHES {
                                            break 'lines;
                                        }
                                        found.push(hit(path, n as u32, line, m.range()));
                                    }
                                }
                                if found.len() > before {
                                    files_hit.fetch_add(1, Ordering::Relaxed);
                                    if found.len() >= 100 {
                                        let _ = tx.send(Batch::Found(std::mem::take(&mut found)));
                                        wake();
                                    }
                                }
                            }
                            let _ = tx.send(Batch::Found(found));
                        });
                    }
                });
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let _ = tx.send(Batch::Done {
                    files: files_hit.load(Ordering::Relaxed),
                });
                wake();
            });
        self.job = Some(Job { rx, cancel });
    }

    /// Each frame: search when the search changed, collect matches, keep
    /// the preview on the selected one, and act on the popup's requests.
    pub fn sync(&mut self, main: &mut WidgetTree, ctx: &Ctx) -> Outcome {
        // Its window (ADR 0013): gone (closed by the system), or left for
        // the IDE (a click there closes it unless it's pinned, as
        // IntelliJ's). Its frame is remembered either way.
        if let Some(win) = self.ui.as_ref().map(|u| u.window) {
            match main.window(win) {
                None => {
                    self.ui = None;
                    let text = self.shared.borrow().search.query.text.clone();
                    self.remember(text);
                }
                Some(w) => {
                    self.frame = Some(w.frame);
                    if w.was_focused && main.is_window_focused() && !self.shared.borrow().pinned {
                        self.close(main);
                    }
                }
            }
        }
        let search = self.shared.borrow().current();
        if self.ui.is_some() && self.searched.as_ref() != Some(&search) {
            match Self::files(&search, ctx) {
                Ok(files) => {
                    self.classify = ctx.classify.clone();
                    self.start(
                        search.query.clone(),
                        files,
                        ctx.open.clone(),
                        ctx.index.clone(),
                        ctx.wake.clone(),
                    );
                    self.searched = Some(search.clone());
                }
                Err(why) => {
                    if let Some(j) = self.job.take() {
                        j.cancel.store(true, Ordering::Relaxed);
                    }
                    self.shared.borrow_mut().replace(Vec::new());
                    self.status = why;
                    // Try again once the files are listed.
                    if self.status != "Indexing…" {
                        self.searched = Some(search.clone());
                    }
                }
            }
        }
        self.collect();
        let Some(win) = self.ui.as_ref().map(|u| u.window) else {
            return Outcome::None;
        };
        let (outcome, close) = match main.window_tree(win) {
            Some(tree) => self.sync_ui(tree, &search, ctx),
            None => (Outcome::None, false),
        };
        if close {
            self.close(main);
        }
        outcome
    }

    /// The popup's widgets (on its window's tree): status, error, scope
    /// fields, the list, the preview, recent searches, the confirmation,
    /// and its requests. Returns what to do, and whether to close it.
    fn sync_ui(&mut self, tree: &mut WidgetTree, search: &Search, ctx: &Ctx) -> (Outcome, bool) {
        let Some(ui) = &mut self.ui else {
            return (Outcome::None, false);
        };
        crate::set_label(tree, ui.status, self.status.clone());
        // The pin and filter show their state; Open in Find Window needs
        // matches.
        let now = {
            let s = self.shared.borrow();
            (
                s.pinned,
                s.search.context != Context::Anywhere,
                !s.hits.is_empty(),
            )
        };
        if now != ui.shown {
            ui.shown = now;
            for (id, on) in [(ui.pin, now.0), (ui.filter, now.1)] {
                if let Some(r) = tree
                    .get_mut_quiet::<IconBar>(id)
                    .and_then(|b| b.set_on(0, on))
                {
                    tree.invalidate(r);
                }
            }
            if let Some(b) = tree.get_mut::<Button>(ui.open_button) {
                b.set_enabled(now.2);
            }
        }
        // The search context, chosen.
        if let Some((menu, chosen)) = &ui.filter_menu {
            if let Some(i) = chosen.get() {
                let menu = *menu;
                ui.filter_menu = None;
                tree.close_overlay(menu);
                self.shared.borrow_mut().search.context = CONTEXTS[i].0;
                tree.set_focus(Some(ui.field));
            } else if !tree.is_overlay(*menu) {
                ui.filter_menu = None;
            }
        }
        let bad = search.query.regex().is_err() && !search.query.text.is_empty();
        if let Some(f) = tree.get_mut_quiet::<SearchField>(ui.field)
            && f.error != bad
        {
            f.error = bad;
            let r = tree.frame(ui.field);
            tree.invalidate(r);
        }
        // The folder field under Directory, the scope's pop-up under Scope.
        let tab = self.shared.borrow().tab;
        if tab != ui.tabs_shown {
            ui.tabs_shown = tab;
            tree.set_hidden(ui.dir_field, tab != 1);
            tree.set_hidden(ui.scope_button, tab != 2);
            if tab == 1 {
                tree.set_focus(Some(ui.dir_field));
            }
        }
        // The list follows the hits and the selection; the preview, the
        // selected hit.
        let r = tree.frame(ui.list);
        tree.invalidate(r);
        let hit = {
            let s = self.shared.borrow();
            s.hits.get(s.selected).cloned()
        };
        if hit != ui.previewed {
            Self::show_preview(tree, ui, hit.clone(), &search.query, ctx);
            ui.previewed = hit;
        }
        // Recent searches.
        if let Some((h, chosen)) = &ui.history {
            if let Some(i) = chosen.get() {
                let h = *h;
                ui.history = None;
                tree.close_overlay(h);
                if let Some(text) = self.history.get(i).cloned() {
                    self.shared.borrow_mut().search.query.text = text.clone();
                    if let Some(f) = tree.get_mut::<SearchField>(ui.field) {
                        f.set_text(text);
                    }
                }
                tree.set_focus(Some(ui.field));
            } else if !tree.is_overlay(*h) {
                ui.history = None;
            }
        }
        // Replace All, confirmed (or not).
        if let Some((d, choice, _)) = &ui.confirm
            && let Some(c) = choice.get()
        {
            let d = *d;
            let edit = ui.confirm.take().map(|(.., e)| e);
            tree.close_overlay(d);
            tree.set_focus(Some(ui.field));
            if c == 0
                && let Some(edit) = edit
            {
                self.searched = None;
                return (Outcome::Edit(edit), false);
            }
        }
        let requests: Vec<Request> = std::mem::take(&mut self.shared.borrow_mut().requests);
        for r in requests {
            match r {
                Request::Close => return (Outcome::None, true),
                Request::History(at) => self.show_history(tree, at),
                Request::Filter(at) => self.show_filter(tree, at),
                Request::Open => {
                    let Some(hit) = self.selected() else {
                        continue;
                    };
                    let text = self.shared.borrow().search.query.text.clone();
                    self.remember(text);
                    let pinned = self.shared.borrow().pinned;
                    return (Outcome::Navigate(hit.path, hit.line, hit.start), !pinned);
                }
                Request::FindWindow => {
                    let (title, usages, new_tab, search) = {
                        let s = self.shared.borrow();
                        (
                            s.search.query.text.clone(),
                            s.hits.iter().map(Hit::usage).collect(),
                            s.new_tab,
                            s.search.clone(),
                        )
                    };
                    return (Outcome::FindWindow(title, usages, new_tab, search), true);
                }
                Request::Replace | Request::ReplaceAll => {
                    let only = if r == Request::Replace {
                        match self.selected() {
                            Some(h) => Some(h),
                            None => continue,
                        }
                    } else {
                        None
                    };
                    let (hits, replacement, preserve) = {
                        let s = self.shared.borrow();
                        (s.hits.clone(), s.replacement.clone(), s.preserve_case)
                    };
                    let edit = replace_edit(
                        &search.query,
                        &hits,
                        only.as_ref(),
                        &replacement,
                        preserve,
                        &|p| match ctx.open.get(p) {
                            Some(t) => Some(t.to_string()),
                            None => oxide_text::read_text(p).ok().map(|(t, _)| t),
                        },
                    );
                    let text = self.shared.borrow().search.query.text.clone();
                    self.remember(text);
                    let Some(edit) = edit else {
                        continue;
                    };
                    if r == Request::Replace {
                        // Search again once it's applied.
                        self.searched = None;
                        return (Outcome::Edit(edit), false);
                    }
                    // Files that aren't open change on disk, past undo:
                    // ask first, as IntelliJ does.
                    let (n, files) = edit.changes.iter().fold((0, 0), |(n, f), c| match c {
                        oxide_lsp::FileChange::Edit { edits, .. } => (n + edits.len(), f + 1),
                        _ => (n, f),
                    });
                    let (query, with) = {
                        let s = self.shared.borrow();
                        (s.search.query.text.clone(), s.replacement.clone())
                    };
                    let message = format!(
                        "Replace {n} occurrence{} of '{query}' with '{with}' in {files} file{}?",
                        if n == 1 { "" } else { "s" },
                        if files == 1 { "" } else { "s" }
                    );
                    let (d, choice) = oxide_ui::kit::widgets::Dialog::show(
                        tree,
                        "Replace All",
                        &[
                            &message,
                            "Files that aren't open are changed on disk, past Undo.",
                        ],
                        &["Replace", "Cancel"],
                        0,
                        1,
                    );
                    if let Some(ui) = &mut self.ui {
                        ui.confirm = Some((d, choice, edit));
                    }
                }
            }
        }
        (Outcome::None, false)
    }

    /// Take the running search's batches: the first matches replace the
    /// list, later ones add to it; when it's done, sort and count.
    fn collect(&mut self) {
        if let Some(job) = &self.job {
            while let Ok(b) = job.rx.try_recv() {
                match b {
                    Batch::Found(f) if self.fresh => {
                        if !f.is_empty() {
                            self.fresh = false;
                            self.shared.borrow_mut().replace(f);
                        }
                    }
                    Batch::Found(f) => self.shared.borrow_mut().hits.extend(f),
                    Batch::Done { files } => {
                        if std::mem::take(&mut self.fresh) {
                            self.shared.borrow_mut().replace(Vec::new());
                        }
                        // Files were read in parallel: in order now, the
                        // selected match kept.
                        {
                            let mut sh = self.shared.borrow_mut();
                            // The selected match stays selected, unless it's
                            // the first (nothing chosen yet): the first then.
                            let chosen = (sh.selected > 0)
                                .then(|| sh.hits.get(sh.selected).cloned())
                                .flatten();
                            sh.hits.sort_by(|a, b| {
                                (&a.path, a.line, a.start).cmp(&(&b.path, b.line, b.start))
                            });
                            if let Some(c) = chosen
                                && let Some(i) = sh.hits.iter().position(|h| *h == c)
                            {
                                sh.selected = i;
                            }
                            // Rows moved: the list shapes them again (its
                            // rows are cached by position).
                            sh.generation += 1;
                        }
                        let n = self.shared.borrow().hits.len();
                        self.status = if n == 0 {
                            String::new()
                        } else {
                            let more = if n >= MAX_MATCHES { "+" } else { "" };
                            format!(
                                "{n}{more} match{} in {files} file{}",
                                if n == 1 { "" } else { "es" },
                                if files == 1 { "" } else { "s" }
                            )
                        };
                        self.job = None;
                        break;
                    }
                }
            }
        }
    }

    fn selected(&self) -> Option<Hit> {
        let s = self.shared.borrow();
        s.hits.get(s.selected).cloned()
    }

    /// The selected match's file in the preview, the match selected and
    /// centred, every match highlighted.
    fn show_preview(
        tree: &mut WidgetTree,
        ui: &mut Ui,
        hit: Option<Hit>,
        query: &Query,
        ctx: &Ctx,
    ) {
        let Some(hit) = hit else {
            if let Some((e, _)) = ui.preview.take() {
                tree.remove(e);
            }
            crate::set_label(tree, ui.preview_name, String::new());
            crate::set_label(tree, ui.preview_dir, String::new());
            return;
        };
        if ui.preview.as_ref().is_none_or(|(_, p)| *p != hit.path) {
            if let Some((e, _)) = ui.preview.take() {
                tree.remove(e);
            }
            let text = match ctx.open.get(&hit.path) {
                Some(t) => t.to_string(),
                None => oxide_text::read_text(&hit.path)
                    .map(|(t, _)| t)
                    .unwrap_or_default(),
            };
            let mut editor = (ctx.preview)(&hit.path, &text);
            let _ = editor.set_search(query.find_all(&text).unwrap_or_default());
            let e = tree.add_child(ui.preview_box, editor);
            ui.preview = Some((e, hit.path.clone()));
            let name = hit
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let rel = hit.path.strip_prefix(ctx.root).unwrap_or(&hit.path);
            let dir = rel
                .parent()
                .map_or_else(String::new, |d| d.display().to_string());
            crate::set_label(tree, ui.preview_name, name);
            crate::set_label(tree, ui.preview_dir, dir);
        }
        if let Some((e, _)) = &ui.preview
            && let Some(v) = tree.get_mut::<EditorView>(*e)
        {
            v.go_to(hit.line, hit.start);
            let end = v.buffer.char_at_utf16(hit.line, hit.end);
            v.buffer.set_caret(end, true);
        }
    }

    /// The search contexts, under the filter button; the current one
    /// ticked.
    fn show_filter(&mut self, tree: &mut WidgetTree, at: Rect) {
        let Some(ui) = &mut self.ui else {
            return;
        };
        if let Some((m, _)) = ui.filter_menu.take() {
            tree.close_overlay(m);
            return;
        }
        let current = self.shared.borrow().search.context;
        let items = CONTEXTS
            .iter()
            .map(|(c, title)| PopupItem {
                label: title.to_string(),
                detail: if *c == current {
                    "✓".into()
                } else {
                    String::new()
                },
                ..Default::default()
            })
            .collect();
        let popup = tree.show_overlay(
            Popup::default(),
            at,
            OverlayOptions {
                placement: Placement::Below,
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Chosen = Rc::default();
        let c = chosen.clone();
        let selected = CONTEXTS
            .iter()
            .position(|(c, _)| *c == current)
            .unwrap_or(0);
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .max_rows(CONTEXTS.len())
            .on_accept(move |_, i| c.set(Some(i)));
        list.set_selected(selected);
        list.overlay = Some(popup);
        tree.add_child(popup, list);
        ui.filter_menu = Some((popup, chosen));
    }

    /// The recent searches, under the field's history icon.
    fn show_history(&mut self, tree: &mut WidgetTree, at: Rect) {
        let Some(ui) = &mut self.ui else {
            return;
        };
        if let Some((h, _)) = ui.history.take() {
            tree.close_overlay(h);
            return;
        }
        if self.history.is_empty() {
            return;
        }
        let items = self
            .history
            .iter()
            .map(|t| PopupItem {
                label: t.clone(),
                ..Default::default()
            })
            .collect();
        let popup = tree.show_overlay(
            Popup::default(),
            at,
            OverlayOptions {
                placement: Placement::Below,
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .max_rows(10)
            .on_accept(move |_, i| c.set(Some(i)));
        list.overlay = Some(popup);
        tree.add_child(popup, list);
        ui.history = Some((popup, chosen));
    }

    #[cfg(test)]
    fn hits(&self) -> Vec<Hit> {
        self.shared.borrow().hits.clone()
    }
}

/// A hit at `line` (number `n`) of `path`, the match at `bytes`.
/// Search Everywhere's Text tab (D-904): the first `limit` places
/// `text` (plain, any case) is in `files`, narrowed by the trigram index
/// when there is one; open editors' text where `open` has it. Gives up
/// once `stop` is set (a newer query).
pub fn text_search(
    text: &str,
    files: &[PathBuf],
    open: &HashMap<PathBuf, ropey::Rope>,
    index: Option<&oxide_index::Handle>,
    limit: usize,
    stop: &AtomicBool,
) -> Vec<Hit> {
    let query = Query {
        text: text.to_string(),
        ..Default::default()
    };
    let Ok(re) = query.regex() else {
        return Vec::new();
    };
    let plan = oxide_index::plan(&query.text, false, false);
    let narrowed: Option<std::collections::HashSet<PathBuf>> = index
        .and_then(|h| h.candidates(&plan))
        .flatten()
        .map(|c| c.into_iter().collect());
    let mut out = Vec::new();
    for path in files {
        if stop.load(Ordering::Relaxed) || out.len() >= limit {
            break;
        }
        if narrowed
            .as_ref()
            .is_some_and(|n| !n.contains(path) && !open.contains_key(path))
        {
            continue;
        }
        let Some(t) = text_of(path, open) else {
            continue;
        };
        for (n, line) in t.lines().enumerate() {
            for m in re.find_iter(line).filter(|m| !m.is_empty()) {
                out.push(hit(path, n as u32, line, m.range()));
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}

fn hit(path: &Path, n: u32, line: &str, bytes: Range<usize>) -> Hit {
    let col = |b: usize| line[..b].encode_utf16().count() as u32;
    // The row shows the line from its first non-blank, at most
    // `EXCERPT` bytes, the match in view.
    let mut from = line.len() - line.trim_start().len();
    if bytes.start > from + EXCERPT / 2 {
        from = floor_char(line, bytes.start - EXCERPT / 4);
    }
    let to = floor_char(line, (from + EXCERPT).max(bytes.end).min(line.len()));
    let mut text = String::new();
    if from > line.len() - line.trim_start().len() {
        text.push('…');
    }
    let shift = text.len();
    text.push_str(&line[from..to]);
    let in_text = (bytes.start - from + shift)..(bytes.end.min(to) - from + shift);
    Hit {
        path: path.to_path_buf(),
        line: n,
        start: col(bytes.start),
        end: col(bytes.end),
        text,
        in_text,
    }
}

/// A file's text: an open editor's, else the disk's (UTF-8 or UTF-16,
/// D-150), unless it's too big or binary.
fn text_of(path: &Path, open: &HashMap<PathBuf, ropey::Rope>) -> Option<String> {
    if let Some(t) = open.get(path) {
        return Some(t.to_string());
    }
    if std::fs::metadata(path).map_or(true, |m| m.len() > MAX_FILE) {
        return None;
    }
    oxide_text::read_text(path).ok().map(|(t, _)| t)
}

/// The char boundary at or before byte `b`.
fn floor_char(s: &str, mut b: usize) -> usize {
    b = b.min(s.len());
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    b
}

/// Every file under `dir` (a folder outside the project), skipping hidden
/// ones.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(t) if t.is_file() => out.push(p),
                _ => {}
            }
            if out.len() > 100_000 {
                return out;
            }
        }
    }
    out.sort();
    out
}

/// A file mask: comma-separated name patterns (`*` any run, `?` one
/// character); `!` before one excludes what it matches. A name matches if
/// any included pattern matches it (or there are none) and no excluded
/// one does. Case-insensitive, as IntelliJ's on macOS.
pub(crate) struct Mask {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Mask {
    pub(crate) fn new(mask: &str) -> Self {
        let (mut include, mut exclude) = (Vec::new(), Vec::new());
        for p in mask.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match p.strip_prefix('!') {
                Some(p) => exclude.push(p.trim().to_lowercase()),
                None => include.push(p.to_lowercase()),
            }
        }
        Self { include, exclude }
    }

    pub(crate) fn matches(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        (self.include.is_empty() || self.include.iter().any(|p| glob(p, &name)))
            && !self.exclude.iter().any(|p| glob(p, &name))
    }
}

/// `*` and `?` wildcards over chars.
fn glob(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// `replacement` shaped like `matched` (Preserve Case): all capitals,
/// a capital first, or as typed.
fn preserve_case(matched: &str, replacement: &str) -> String {
    let letters: Vec<char> = matched.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        replacement.to_uppercase()
    } else if letters.first().is_some_and(|c| c.is_uppercase()) {
        let mut c = replacement.chars();
        c.next()
            .map(|f| f.to_uppercase().chain(c).collect())
            .unwrap_or_default()
    } else if letters.first().is_some_and(|c| c.is_lowercase()) {
        let mut c = replacement.chars();
        c.next()
            .map(|f| f.to_lowercase().chain(c).collect())
            .unwrap_or_default()
    } else {
        replacement.to_string()
    }
}

/// The edit replacing `hits` (all of them, or `only` that one) with
/// `replacement`, found again in each file's text now (`text_of`), so a
/// file changed since the search still gets the right edit; `$1` expands
/// in regex mode. None if nothing matches any more.
fn replace_edit(
    query: &Query,
    hits: &[Hit],
    only: Option<&Hit>,
    replacement: &str,
    preserve: bool,
    text_of: &dyn Fn(&Path) -> Option<String>,
) -> Option<oxide_lsp::WorkspaceEdit> {
    let re = query.regex().ok()?;
    let mut files: Vec<&Path> = Vec::new();
    for h in hits {
        if only.is_none_or(|o| o.path == h.path) && !files.contains(&h.path.as_path()) {
            files.push(&h.path);
        }
    }
    let mut changes = Vec::new();
    for path in files {
        let Some(text) = text_of(path) else {
            continue;
        };
        let mut edits = Vec::new();
        for (n, line) in text.lines().enumerate() {
            if only.is_some_and(|o| o.line as usize != n) {
                continue;
            }
            for caps in re.captures_iter(line) {
                let m = caps.get(0).unwrap();
                if m.is_empty() {
                    continue;
                }
                let col = |b: usize| line[..b].encode_utf16().count() as u32;
                let (start, end) = (col(m.start()), col(m.end()));
                if only.is_some_and(|o| o.start != start) {
                    continue;
                }
                let mut with = String::new();
                if query.regex {
                    caps.expand(replacement, &mut with);
                } else {
                    with = replacement.to_string();
                }
                if preserve {
                    with = preserve_case(m.as_str(), &with);
                }
                let at = |c: u32| oxide_lsp::Position {
                    line: n as u32,
                    character: c,
                };
                edits.push((
                    oxide_lsp::Range {
                        start: at(start),
                        end: at(end),
                    },
                    with,
                ));
            }
        }
        if !edits.is_empty() {
            changes.push(oxide_lsp::FileChange::Edit {
                uri: oxide_lsp::path_to_uri(path),
                version: None,
                edits,
            });
        }
    }
    (!changes.is_empty()).then_some(oxide_lsp::WorkspaceEdit {
        changes,
        unsupported: false,
        cursor: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-fif-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run(f: &mut FindInFiles) -> usize {
        let job = f.job.take().unwrap();
        let mut files_hit = 0;
        while let Ok(b) = job.rx.recv() {
            match b {
                Batch::Found(u) => f.shared.borrow_mut().hits.extend(u),
                Batch::Done { files } => {
                    files_hit = files;
                    break;
                }
            }
        }
        files_hit
    }

    #[test]
    fn searches_files_and_open_text_in_the_background() {
        let dir = temp("search");
        std::fs::write(dir.join("a.txt"), "alpha beta\nbeta alpha\n").unwrap();
        std::fs::write(dir.join("b.txt"), "gamma\n").unwrap();
        std::fs::write(dir.join("c.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let files = vec![dir.join("a.txt"), dir.join("b.txt"), dir.join("c.bin")];
        // b.txt is open with unsaved text.
        let open: HashMap<PathBuf, ropey::Rope> =
            [(dir.join("b.txt"), ropey::Rope::from_str("alpha é alpha\n"))].into();
        let mut f = FindInFiles::default();
        f.start(
            Query {
                text: "alpha".into(),
                ..Default::default()
            },
            files,
            open,
            None,
            Arc::new(|| {}),
        );
        assert_eq!(run(&mut f), 2);
        let mut cols: Vec<(String, u32, u32)> = f
            .hits()
            .iter()
            .map(|u| {
                (
                    u.path.file_name().unwrap().to_string_lossy().into(),
                    u.line,
                    u.start,
                )
            })
            .collect();
        cols.sort();
        assert_eq!(
            cols,
            [
                ("a.txt".into(), 0, 0),
                ("a.txt".into(), 1, 5),
                ("b.txt".into(), 0, 0),
                ("b.txt".into(), 0, 8),
            ],
            "the open (unsaved) text of b.txt, UTF-16 columns"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new search's matches replace the last's only once they come, so
    /// the list doesn't blink empty while you type.
    #[test]
    fn the_last_matches_stay_until_new_ones_come() {
        let dir = temp("hold");
        std::fs::write(dir.join("a.txt"), "alpha\nbeta\n").unwrap();
        let files = vec![dir.join("a.txt")];
        let search = |f: &mut FindInFiles, text: &str| {
            f.start(
                Query {
                    text: text.into(),
                    ..Default::default()
                },
                files.clone(),
                HashMap::new(),
                None,
                Arc::new(|| {}),
            );
        };
        let wait = |f: &mut FindInFiles| {
            while f.job.is_some() {
                f.collect();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let mut f = FindInFiles::default();
        search(&mut f, "alpha");
        wait(&mut f);
        assert_eq!(f.hits().len(), 1);
        let generation = f.shared.borrow().generation;
        // A new search: until its matches come, the old ones show.
        search(&mut f, "beta");
        assert_eq!(f.hits()[0].line, 0, "alpha's match, still");
        wait(&mut f);
        assert_eq!(f.hits()[0].line, 1, "replaced by beta's");
        assert!(
            f.shared.borrow().generation > generation,
            "the list shapes again"
        );
        // Sorting when the search ends moves rows: that's a new generation
        // too, or rows would keep their old text under new highlights.
        let before = f.shared.borrow().generation;
        search(&mut f, "beta");
        wait(&mut f);
        assert!(
            f.shared.borrow().generation >= before + 2,
            "replaced, then sorted"
        );
        // Nothing found: the list empties when the search ends.
        search(&mut f, "gamma");
        assert_eq!(f.hits().len(), 1);
        wait(&mut f);
        assert!(f.hits().is_empty());
        // A bad pattern keeps what's there.
        search(&mut f, "beta");
        wait(&mut f);
        f.start(
            Query {
                text: "(".into(),
                regex: true,
                ..Default::default()
            },
            files.clone(),
            HashMap::new(),
            None,
            Arc::new(|| {}),
        );
        assert_eq!(f.hits().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The search context keeps matches in, or out of, comments and
    /// strings as the classifier marks them (D-199).
    #[test]
    fn the_search_context_filters_by_comment_and_string() {
        let dir = temp("context");
        let a = dir.join("a.rs");
        std::fs::write(&a, "let x = 1; // x\nlet s = \"x\";\n").unwrap();
        // `//` to the end is a comment, quotes are a string.
        let classify: Classifier = Arc::new(|_, text: &str| {
            text.lines()
                .map(|l| {
                    let mut v = Vec::new();
                    if let Some(i) = l.find("//") {
                        v.push((i..l.len(), Region::Comment));
                    }
                    if let (Some(i), Some(j)) = (l.find('"'), l.rfind('"'))
                        && j > i
                    {
                        v.push((i..j + 1, Region::String));
                    }
                    v
                })
                .collect()
        });
        let find = |context: Context| {
            let mut f = FindInFiles {
                classify: Some(classify.clone()),
                ..Default::default()
            };
            f.shared.borrow_mut().search.context = context;
            f.start(
                Query {
                    text: "x".into(),
                    words: true,
                    ..Default::default()
                },
                vec![a.clone()],
                HashMap::new(),
                None,
                Arc::new(|| {}),
            );
            run(&mut f);
            let mut at: Vec<(u32, u32)> = f.hits().iter().map(|h| (h.line, h.start)).collect();
            at.sort();
            at
        };
        assert_eq!(find(Context::Anywhere), [(0, 4), (0, 14), (1, 9)]);
        assert_eq!(find(Context::InComments), [(0, 14)]);
        assert_eq!(find(Context::InStrings), [(1, 9)]);
        assert_eq!(find(Context::ExceptCommentsAndStrings), [(0, 4)]);
        assert_eq!(find(Context::ExceptComments), [(0, 4), (1, 9)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_row_shows_the_line_from_its_text_with_the_match_marked() {
        let h = hit(Path::new("a.rs"), 3, "    let x = fetch(id);", 12..17);
        assert_eq!(h.text, "let x = fetch(id);", "leading blanks dropped");
        assert_eq!(&h.text[h.in_text.clone()], "fetch");
        assert_eq!((h.start, h.end), (12, 17));
        // Far along a long line: an ellipsis, the match still in view.
        let long = format!("{}needle", "x".repeat(500));
        let h = hit(Path::new("a.rs"), 0, &long, 500..506);
        assert!(h.text.starts_with('…'));
        assert_eq!(&h.text[h.in_text.clone()], "needle");
    }

    /// The Find window's Rerun (D-236): the search again over its files,
    /// open editors' text over the disk's, in its context.
    #[test]
    fn a_search_runs_again() {
        let dir = std::env::temp_dir().join(format!("oxide-rerun-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.rs"), dir.join("b.rs"));
        std::fs::write(&a, "fn update() {}\n// update\n").unwrap();
        std::fs::write(&b, "nothing\n").unwrap();
        let mut search = Search {
            query: Query {
                text: "update".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let files = vec![a.clone(), b.clone()];
        let mut open = HashMap::new();
        let found = rerun_search(&search, &files, &open, None);
        let at: Vec<(u32, u32)> = found.iter().map(|u| (u.line, u.start)).collect();
        assert_eq!(at, [(0, 3), (1, 3)]);
        // An open editor's text, not the disk's.
        open.insert(b.clone(), ropey::Rope::from_str("x update\n"));
        assert_eq!(rerun_search(&search, &files, &open, None).len(), 3);
        // Except comments: the classifier says line 1 of a.rs is one.
        search.context = Context::ExceptComments;
        let classify: Classifier = Arc::new(|p: &Path, _: &str| {
            if p.ends_with("a.rs") {
                vec![Vec::new(), vec![(0..9, Region::Comment)]]
            } else {
                Vec::new()
            }
        });
        let found = rerun_search(&search, &files, &open, Some(&classify));
        assert_eq!(found.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_masks_include_and_exclude() {
        let m = Mask::new("*.rs, !*_test.rs");
        assert!(m.matches("main.rs"));
        assert!(m.matches("MAIN.RS"), "case-insensitive");
        assert!(!m.matches("lib_test.rs"));
        assert!(!m.matches("notes.toml"));
        let m = Mask::new("!*.lock");
        assert!(m.matches("notes.toml") && !m.matches("deps.lock"));
        assert!(glob("a?c*", "abcdef") && !glob("a?c", "ac"));
    }

    #[test]
    fn replacing_expands_groups_preserves_case_and_can_do_just_one() {
        let dir = temp("replace");
        let a = dir.join("a.rs");
        std::fs::write(&a, "fn get_id() {}\nlet Get = get_id();\n").unwrap();
        let query = Query {
            text: "get_(\\w+)".into(),
            regex: true,
            ..Default::default()
        };
        let mut f = FindInFiles::default();
        f.start(
            query.clone(),
            vec![a.clone()],
            HashMap::new(),
            None,
            Arc::new(|| {}),
        );
        run(&mut f);
        let hits = f.hits();
        assert_eq!(hits.len(), 2);
        let text_of = |p: &Path| std::fs::read_to_string(p).ok();
        let edit = replace_edit(&query, &hits, None, "fetch_$1", false, &text_of).unwrap();
        let oxide_lsp::FileChange::Edit { edits, .. } = &edit.changes[0] else {
            panic!("an edit");
        };
        let texts: Vec<&str> = edits.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(texts, ["fetch_id", "fetch_id"], "groups expand");
        // Just the selected one (the second).
        let edit = replace_edit(&query, &hits, Some(&hits[1]), "x", false, &text_of).unwrap();
        let oxide_lsp::FileChange::Edit { edits, .. } = &edit.changes[0] else {
            panic!("an edit");
        };
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].0.start.line, 1);
        assert_eq!(preserve_case("Get", "fetch"), "Fetch");
        assert_eq!(preserve_case("GET", "fetch"), "FETCH");
        assert_eq!(preserve_case("get", "Fetch"), "fetch");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod measure {
    use super::*;

    /// A search's time with and without the trigram index (ignored: run
    /// by hand with `FIF_ROOT`).
    #[test]
    #[ignore]
    fn measure_find_in_files() {
        let root = std::env::var("FIF_ROOT").map(PathBuf::from).unwrap();
        // Folders to leave out: `EXCLUDE`, comma-separated (`.git` by default).
        let excluded: Vec<String> = std::env::var("EXCLUDE")
            .unwrap_or_else(|_| ".git".into())
            .split(',')
            .map(String::from)
            .collect();
        let files: Vec<PathBuf> = crate::search::walk(&root, &excluded)
            .into_iter()
            .map(|p| root.join(p))
            .collect();
        let t = std::time::Instant::now();
        let service =
            oxide_index::IndexService::start(root.clone(), excluded, None, Arc::new(|| {}));
        while !service.handle().ready() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        eprintln!("{} files; index built in {:?}", files.len(), t.elapsed());
        for q in [
            "fetch",
            "set_needs_display_in",
            "zzqqxx_none",
            "fn [a-z]+_damage",
        ] {
            for index in [None, Some(service.handle())] {
                let mut f = FindInFiles::default();
                let t = std::time::Instant::now();
                let with = index.is_some();
                f.start(
                    Query {
                        text: q.into(),
                        regex: q.contains('['),
                        ..Default::default()
                    },
                    files.clone(),
                    HashMap::new(),
                    index,
                    Arc::new(|| {}),
                );
                let job = f.job.take().unwrap();
                let mut n = 0;
                while let Ok(b) = job.rx.recv() {
                    match b {
                        Batch::Found(h) => n += h.len(),
                        Batch::Done { .. } => break,
                    }
                }
                eprintln!(
                    "{q:>24} {}: {n:>5} matches in {:?}",
                    if with { "indexed" } else { "scanned" },
                    t.elapsed()
                );
            }
        }
    }
}
