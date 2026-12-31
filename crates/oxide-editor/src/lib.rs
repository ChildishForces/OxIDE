//! The code editor component, as a `kit` widget (ADR 0001).
//!
//! Paints a [`Buffer`] with a gutter, syntax colors, selection, caret,
//! inline IME preedit, diagnostics (wavy underlines, error stripe, hover
//! tooltip) and handles keyboard/mouse input with JetBrains-style
//! shortcuts. Analysis results arrive from outside via
//! [`EditorView::set_diagnostics`]; the view never runs analysis itself
//! (D-033).
//!
//! Damage is precise (D-049): each event compares what it changed and
//! invalidates only those rows. Typing repaints the edited line, moving the
//! caret repaints two lines, the caret blink repaints only the caret, and
//! new diagnostics repaint only the lines whose problems changed.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub mod inlay;
pub mod snippet;
pub mod table;

pub use inlay::Inlay;
pub use oxide_render::SpanStyle;
pub use table::{
    CellAlign, TableCell, TableClick, TableFinder, TableMarker, TableOptions, TableRow, TextTable,
};

/// A piece of the hints over a line (D-481), as IntelliJ's code vision
/// over a declaration: "3 usages", an author with a person icon. Shown on
/// a row of their own before the line's text; a click on one is the
/// owner's (`take_hint_clicks`).
#[derive(Clone, Debug, PartialEq)]
pub struct HintPart {
    pub text: String,
    pub icon: Option<oxide_render::Icon>,
}

/// A line's debug values (S22: inline values that changed, clicked for
/// their popup; inline watches): its parts, drawn three spaces apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugValue {
    pub line: usize,
    pub parts: Vec<ValuePart>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValuePart {
    /// What it shows (`count: 3`).
    pub text: String,
    /// What it's the value of (a local's name, a watch's expression), for
    /// its popup.
    pub expr: String,
    /// It changed since the program last stopped here.
    pub changed: bool,
}

/// Between a line's values.
const VALUE_GAP: &str = "   ";

/// Text dragged out of an editor and let go elsewhere (S22, S23).
#[derive(Clone, Debug, PartialEq)]
pub struct TextDrop {
    pub text: String,
    /// Where it was let go (window points).
    pub at: (f32, f32),
    /// ⌥ held: copied, else moved (the source's text goes once it lands).
    pub copy: bool,
    /// Where it came from (chars) and the text's version then.
    pub range: Range<usize>,
    pub version: u64,
}

/// A drag adding a selection (S23).
enum AddDrag {
    Range,
    Block(Vec<Selection>, (usize, usize)),
}

/// A selection being dragged (S22).
#[derive(Clone, Debug, PartialEq)]
struct TextDrag {
    range: Range<usize>,
    /// Where it was pressed (chars, and the point).
    at: usize,
    press: (f32, f32),
    /// Moved far enough to be a drag.
    active: bool,
    /// Where it would go in the text, if over it.
    drop: Option<usize>,
}

/// What the floating button draws in: pressed, its glass grows.
fn floating_drawn(r: Rect) -> Rect {
    let m = GLASS_OVERDRAW;
    Rect::new(r.x - m, r.y - m, r.w + 2.0 * m, r.h + 2.0 * m)
}

/// A button floating at the top right of an editor's text, under the
/// problems widget (S22: IntelliJ's Load Cargo Changes): its icon, the
/// tip shown beside it on hover, and the action a click performs.
#[derive(Clone)]
pub struct FloatingButton {
    pub icon: oxide_render::Icon,
    pub tip: String,
    pub action: oxide_ui::kit::Action,
}

impl PartialEq for FloatingButton {
    fn eq(&self, o: &Self) -> bool {
        self.tip == o.tip && self.action == o.action
    }
}

/// One of an error's related places (S21): where it is (chars), what the
/// compiler says of it, and whether it's the error's own place.
#[derive(Clone, Debug, PartialEq)]
pub struct RelatedMark {
    pub range: Range<usize>,
    pub label: String,
    pub primary: bool,
}

/// Between hint pieces on their row, and from an icon to its text.
const HINT_GAP: f32 = 14.0;
const HINT_ICON: f32 = 12.0;

/// ⌘-hover link underline (Darcula's hyperlink blue).
const LINK: theme::Token = theme::EDITOR_LINK;
/// Snippet tab stops: the current one and the others.
const SNIPPET_CURRENT: theme::Token = theme::SNIPPET_CURRENT;
const SNIPPET_STOP: theme::Token = theme::SNIPPET_STOP;
use oxide_render::{Color, Quad, Rect, ShapedLine, TextStyle};
use oxide_text::{Buffer, Motion, Selection};
use oxide_ui::anim::Momentum;
use oxide_ui::kit::glass::{GLASS_OVERDRAW, GLASS_RADIUS, GlassLook};
use oxide_ui::kit::widgets::scrollbars::{self, Geometry, Scrollbars};
use oxide_ui::kit::widgets::{DocRow, DocRowKind};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget};
use oxide_ui::text_input::Preedit;
use oxide_ui::theme::{self, Paint};
use winit::event::Ime;

pub const LINE_HEIGHT: f32 = 20.0;
pub const FONT_SIZE: f32 = 13.0;
const ERROR: theme::Token = theme::EDITOR_ERROR;
const ERROR_STRIPE: theme::Token = theme::EDITOR_ERROR_STRIPE;
/// A labelled fold's row (a diff's collapsed unchanged lines, D-297).
const FOLD_ROW: theme::Token = theme::FOLD_ROW;
/// The scrollbar lens's lines (S23).
const LENS_LINES: usize = 7;
const SCROLLBAR: theme::Token = theme::EDITOR_SCROLLBAR;
/// The scrollbar thumb stays this far from the track's top and bottom.
const SCROLLBAR_PAD: f32 = 2.0;
/// IntelliJ's default caret blink period.
const BLINK: Duration = oxide_ui::theme::motion::CARET_BLINK;
/// Inlay hints by line, as spliced in.
type InlaysByLine = HashMap<usize, Vec<inlay::Insert>>;

/// Width of the scrollbar / error-stripe track on the right.
const TRACK: f32 = 12.0;
/// The minimap (D-147): its width, each line's height and each
/// character's width (logical px), and the inset of its text.
const MINIMAP_W: f32 = 110.0;
const MINI_LINE: f32 = 2.0;
const MINI_CHAR: f32 = 1.0;
const MINI_INSET: f32 = 6.0;
/// Minimap lines whose styles changed, pulled again per frame (D-205).
const MINI_RESTYLE_ROWS: usize = 48;
const MINI_RESTYLE_EVERY: Duration = Duration::from_millis(8);
const MINI_SLIDER: theme::Token = theme::MINIMAP_SLIDER;
const MINI_SLIDER_HOVER: theme::Token = theme::MINIMAP_SLIDER_HOVER;

/// A line's blocks in the minimap: (first column, columns, colour).
type MiniRuns = std::rc::Rc<Vec<(u16, u16, Color)>>;

/// A changed range of lines against version control (D-152), marked in the
/// gutter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeMarker {
    /// The lines now (empty for a deletion: before `lines.start`).
    pub lines: Range<usize>,
    pub kind: ChangeKind,
    /// Staged (D-655, the staging area): drawn hollow, as IntelliJ's.
    pub staged: bool,
    /// Only whitespace changed (S19): drawn grey, as IntelliJ's.
    pub whitespace: bool,
}

/// A line's coverage (S14), as IntelliJ's gutter shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Run (every branch on it taken).
    Full,
    /// Run, but a branch on it never taken.
    Partial,
    /// Never run.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

/// A language's comment syntax (D-251), for Comment with Line Comment
/// (⌘/) and Block Comment (⌥⌘/).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommentTokens {
    pub line: Option<String>,
    pub block: Option<(String, String)>,
    /// A line comment that closes too (S19: Markdown's `[//]: # (…)`).
    pub line_wrap: Option<(String, String)>,
}

/// A breakpoint in the gutter (D-167): drawn over its line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakpointMark {
    /// The owner's id for it (it follows edits, the owner keeps the rest).
    pub id: u64,
    /// 0-based.
    pub line: usize,
    pub kind: BreakpointKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointKind {
    Line,
    /// With a condition or hit count.
    Conditional,
    /// Logs instead of stopping.
    Log,
    Disabled,
    /// Set, but the debugger couldn't place it in code.
    Unverified,
    /// Breakpoints are muted (S14): IntelliJ's grey dot, and its ring for
    /// a disabled one.
    Muted,
    MutedDisabled,
}

/// IntelliJ's breakpoint red, log points' orange, the execution line's
/// blue.
const BREAKPOINT: theme::Token = theme::BREAKPOINT;
const LOGPOINT: theme::Token = theme::LOGPOINT;
const EXECUTION_LINE: theme::Token = theme::EXECUTION_LINE;
const DEBUG_VALUE: theme::Token = theme::DEBUG_VALUE;
const DEBUG_VALUE_CHANGED: theme::Token = theme::DEBUG_VALUE_CHANGED;

/// Change marker colours (IntelliJ's New UI dark gutter).
const CHANGE_ADDED: theme::Token = theme::CHANGE_ADDED;
const CHANGE_MODIFIED: theme::Token = theme::CHANGE_MODIFIED;
const CHANGE_DELETED: theme::Token = theme::CHANGE_DELETED;
/// The change bar's width, at the gutter's right edge.
const CHANGE_W: f32 = 3.0;

thread_local! {
    /// What was copied or cut in editors, newest first (D-587): Paste
    /// from History's list.
    static HISTORY: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The last copy, if it took whole lines (copied with nothing
    /// selected): pasting exactly that goes in above the caret's line.
    static LINEWISE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// How many copies Paste from History keeps (IntelliJ's default).
const HISTORY_MAX: usize = 100;

/// Remember a copy for Paste from History (D-587); `whole_lines` if it
/// took the carets' lines with nothing selected.
pub fn remember_copied(text: &str, whole_lines: bool) {
    if text.is_empty() {
        return;
    }
    HISTORY.with(|h| {
        let mut h = h.borrow_mut();
        h.retain(|t| t != text);
        h.insert(0, text.to_string());
        h.truncate(HISTORY_MAX);
    });
    LINEWISE.with(|l| *l.borrow_mut() = whole_lines.then(|| text.to_string()));
}

thread_local! {
    /// CamelHumps (S23): word moves and deletes by humps; a double-click
    /// selecting a hump too.
    static CAMEL_HUMPS: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, true)) };
}

/// IntelliJ's Enable Drag'n'Drop functionality in editor (S23): off, a
/// press in the selection starts a new one, as anywhere else.
pub fn set_text_drag(on: bool) {
    TEXT_DRAG.with(|c| c.set(on));
}

thread_local! {
    static TEXT_DRAG: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// IntelliJ's Use "CamelHumps" words (`words`) and Honor "CamelHumps"
/// words settings when selecting on double click (`double_click`, which
/// needs `words`), for every editor.
pub fn set_camel_humps(words: bool, double_click: bool) {
    CAMEL_HUMPS.with(|c| c.set((words, double_click)));
}

fn camel_humps() -> (bool, bool) {
    CAMEL_HUMPS.with(std::cell::Cell::get)
}

thread_local! {
    static VIRTUAL_SPACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// IntelliJ's Allow placement of caret after end of line (S23), for every
/// editor.
pub fn set_virtual_space(on: bool) {
    VIRTUAL_SPACE.with(|c| c.set(on));
}

thread_local! {
    static SPACE_EXPANDS: std::cell::RefCell<Option<SpaceExpands>> = const { std::cell::RefCell::new(None) };
}

/// Whether Space after the line so far expands a live template (D-643).
pub type SpaceExpands = std::rc::Rc<dyn Fn(&str) -> bool>;

/// The live templates' check as Space is typed (D-643): when it says yes,
/// the space isn't typed and [`EditorView::take_space_expansion`] says so.
pub fn set_space_expansion(check: Option<SpaceExpands>) {
    SPACE_EXPANDS.with(|s| *s.borrow_mut() = check);
}

/// What was copied in editors, newest first (D-587).
pub fn clipboard_history() -> Vec<String> {
    HISTORY.with(|h| h.borrow().clone())
}

/// What an editor shows besides its text (D-589), IntelliJ's Editor ▸
/// General ▸ Appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct Visuals {
    pub line_numbers: bool,
    /// A dot for each space, a line for each tab.
    pub whitespace: bool,
    /// A vertical guide at this column.
    pub right_margin: Option<usize>,
    /// ⌘-wheel and pinch change the font size.
    pub zoom_gestures: bool,
    /// What's drawn after the caret's line (D-598, D-1152): its problem,
    /// its blame, or nothing.
    pub after_caret_line: AfterCaretLine,
    /// Zero-width, direction and other invisible characters drawn as
    /// chips with their names (S23).
    pub special_chars: bool,
    /// The fold arrows in the gutter (S23, IntelliJ's Code Folding page).
    pub fold_arrows: FoldArrows,
    /// The code under the mouse previewed beside the scrollbar (S23,
    /// IntelliJ's lens mode).
    pub scrollbar_lens: bool,
}

/// What's drawn after the caret's line (D-1152).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AfterCaretLine {
    /// Its problem, an error before a warning (D-598).
    #[default]
    Problem,
    /// Who last changed it, when and why: the owner's text
    /// ([`EditorView::set_caret_blame`]).
    Blame,
    Nothing,
}

/// When the gutter shows the arrows of blocks that can fold (S23).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FoldArrows {
    /// While the mouse is over the gutter; a folded block's always.
    #[default]
    Hover,
    Always,
    /// No folding outline: no arrows, and no column for them.
    Off,
}

impl Default for Visuals {
    fn default() -> Self {
        Self {
            line_numbers: true,
            whitespace: false,
            right_margin: None,
            zoom_gestures: false,
            after_caret_line: AfterCaretLine::Problem,
            special_chars: true,
            fold_arrows: FoldArrows::Hover,
            scrollbar_lens: true,
        }
    }
}

/// A custom folding region (D-590): its `region` and `endregion` lines,
/// and its description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub first: usize,
    pub last: usize,
    pub name: String,
}

/// Custom folding regions in `lines` (D-590), IntelliJ's: a comment (by
/// `comment`, the language's line comment, or `/*`, `<!--`) starting with
/// `region` and one with `endregion`, nested; C#'s `#region`; NetBeans'
/// `<editor-fold desc="…">`. In order of their first lines.
pub fn find_regions(lines: impl Iterator<Item = String>, comment: Option<&str>) -> Vec<Region> {
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::new();
    for (i, line) in lines.enumerate() {
        let mut t = line.trim();
        for token in comment.into_iter().chain(["/*", "<!--", "#"]) {
            if let Some(rest) = t.strip_prefix(token) {
                t = rest.trim_start();
                break;
            }
        }
        let t = t.trim_end_matches("-->").trim_end_matches("*/").trim();
        let word = |w: &str| {
            t.strip_prefix(w)
                .filter(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
                .map(str::trim)
        };
        if let Some(name) = word("region") {
            open.push((i, name.to_string()));
        } else if word("endregion").is_some() || t.starts_with("</editor-fold") {
            if let Some((first, name)) = open.pop()
                && i > first
            {
                out.push(Region {
                    first,
                    last: i,
                    name,
                });
            }
        } else if let Some(rest) = t.strip_prefix("<editor-fold") {
            let name = rest
                .split_once("desc=\"")
                .and_then(|(_, d)| d.split_once('"'))
                .map_or("", |(d, _)| d);
            open.push((i, name.to_string()));
        }
    }
    out.sort_by_key(|r| r.first);
    out
}

/// A problem to underline. Positions are byte offsets within the line.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorDiagnostic {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub message: String,
    /// An error, else a warning (D-590).
    pub error: bool,
    /// A runtime error (D-629: a failed test's line), IntelliJ's
    /// `RUNTIME_ERROR`: a bold dotted underline in its own colour, and
    /// its own mark on the scrollbar, rather than a wave.
    pub runtime: bool,
    /// How it's drawn (D-710): by its inspection's severity, else by
    /// `error`.
    pub look: Look,
}

/// How a problem is drawn (D-710), IntelliJ's severities' text
/// attributes: an error's red wave, a warning's yellow one, a weak
/// warning's grey one, a typo's green one, a grammar error's, or a
/// user's severity's colour and effect.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    /// By `error`: an error's, else a warning's.
    #[default]
    Auto,
    Error,
    Warning,
    Weak,
    Typo,
    Grammar,
    Custom {
        color: Color,
        effect: Effect,
        stripe: bool,
    },
}

/// An underline's shape (IntelliJ's effect types).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effect {
    #[default]
    Wave,
    Underline,
    BoldUnderline,
    Dotted,
    BoldDotted,
    None,
}

impl EditorDiagnostic {
    /// Its look, `Auto` worked out.
    pub fn look(&self) -> Look {
        match self.look {
            Look::Auto if self.error => Look::Error,
            Look::Auto => Look::Warning,
            l => l,
        }
    }

    /// The underline's colour and shape.
    fn underline(&self) -> (Color, Effect) {
        match self.look() {
            Look::Auto | Look::Error => (ERROR.get(), Effect::Wave),
            Look::Warning => (theme::EDITOR_WARNING.get(), Effect::Wave),
            Look::Weak => (theme::EDITOR_WEAK_WARNING.get(), Effect::Wave),
            Look::Typo => (theme::EDITOR_TYPO.get(), Effect::Wave),
            Look::Grammar => (theme::EDITOR_GRAMMAR.get(), Effect::Wave),
            Look::Custom { color, effect, .. } => (color, effect),
        }
    }

    /// Its mark's colour on the scrollbar, if it has one.
    fn stripe(&self) -> Option<Color> {
        match self.look() {
            Look::Auto | Look::Error => Some(ERROR_STRIPE.get()),
            Look::Warning => Some(theme::EDITOR_WARNING_STRIPE.get()),
            Look::Custom { color, stripe, .. } => stripe.then_some(color),
            Look::Weak | Look::Typo | Look::Grammar => None,
        }
    }
}

/// A click on a line number (D-167): its line, its button and the
/// A local variable's estimated lifetime (S23), shown in the gutter: in
/// use from its declaration's line to its last use's (`used`, lines,
/// inclusive), then held to its scope's end (`held_to`, a line), where
/// it's dropped; `tip` says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lifetime {
    pub used: std::ops::RangeInclusive<usize>,
    pub held_to: usize,
    pub tip: String,
}

/// modifiers held (S19: Shift-click for a logging breakpoint, ⌥-click to
/// enable or disable one, the middle button to remove one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GutterClick {
    pub line: usize,
    pub right: bool,
    pub middle: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Which problems an editor shows (D-590), IntelliJ's highlighting
/// level: all of them, errors only, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProblemLevel {
    #[default]
    All,
    Errors,
    Off,
}

impl ProblemLevel {
    pub const ALL: [ProblemLevel; 3] = [Self::All, Self::Errors, Self::Off];

    /// Its name in the menu.
    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All Problems",
            Self::Errors => "Errors Only",
            Self::Off => "None",
        }
    }

    /// Its name in the remembered state.
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Errors => "errors",
            Self::Off => "off",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.key() == k)
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Errors => "Errors",
            Self::Off => "Off",
        }
    }

    fn shows(self, d: &EditorDiagnostic) -> bool {
        match self {
            Self::All => true,
            Self::Errors => d.error,
            Self::Off => false,
        }
    }
}

/// The problems widget's parts (D-590): the counts (to the next problem),
/// the level (to the next level), previous, next.
/// One severity's icon and count in the problems widget.
const WIDGET_COUNT: f32 = 42.0;
const WIDGET_LEVEL: f32 = 46.0;
const WIDGET_ARROW: f32 = 18.0;
const WIDGET_H: f32 = 20.0;
/// The floating button's size (S22).
const FLOAT_SIZE: f32 = 26.0;

pub type Highlighter = Box<dyn Fn(&str) -> Vec<(Range<usize>, Color)>>;

/// Styles (colour, bold, italic, underline, strikethrough) for rows of the
/// document, pulled by the editor for exactly the rows it draws (the syntax
/// layer implements it, D-077, D-079). Byte ranges are within each line.
pub trait LineStyles {
    fn line_styles(
        &self,
        rope: &ropey::Rope,
        rows: Range<usize>,
    ) -> Vec<Vec<(Range<usize>, SpanStyle)>>;

    /// Moves whenever the styles may have changed other than by an edit (a
    /// parse adopted, new semantic tokens; D-299). Styles that never
    /// change apart from edits keep 0.
    fn generation(&self) -> u64 {
        0
    }
}

fn contains(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h
}

/// The blocks around a line, for sticky headers (D-141): each as (first
/// line, last line), outermost first. The syntax layer implements it from
/// the profile's scope kinds.
pub trait Scopes {
    fn scopes_at(&self, rope: &ropey::Rope, line: usize) -> Vec<(usize, usize)>;

    /// The doc comments touching `lines` (whole), as (first line, last
    /// line, their Markdown), in order: what can render in place (D-215).
    fn doc_blocks_in(
        &self,
        rope: &ropey::Rope,
        lines: Range<usize>,
    ) -> Vec<(usize, usize, String)> {
        let _ = (rope, lines);
        Vec::new()
    }

    /// The blocks starting on `lines`, as (first line, last line), in
    /// order: what can fold (D-212).
    fn blocks_in(&self, rope: &ropey::Rope, lines: Range<usize>) -> Vec<(usize, usize)> {
        let _ = (rope, lines);
        Vec::new()
    }
}

/// The gutter after the line numbers: room for an icon (a run marker,
/// D-142) 4 px clear of the number, as IntelliJ's icon column.
const NUMBER_RIGHT: f32 = 22.0;
/// Further icons on a line (D-493), each this much to the right of the
/// one before; the column widens for the line with the most.
const ICON_STEP: f32 = 16.0;
/// Rendered doc comments (D-215, D-216), as RustRover's: text in the
/// muted green of doc comments, a guide bar at their left, code blocks on
/// a darker background.
const DOC_TEXT: theme::Token = theme::DOC_TEXT;
const DOC_GUIDE: theme::Token = theme::DOC_GUIDE;
const DOC_CODE_BG: theme::Token = theme::DOC_CODE;
/// The popup's prose colour, which rendered rows take as doc text.
const POPUP_PROSE: theme::Token = theme::POPUP_PROSE;

/// Renders of doc comments' Markdown by (its hash, columns).
type DocRenders = HashMap<(u64, usize), std::rc::Rc<Vec<DocRow>>>;

/// A doc comment shown rendered (D-215).
struct RenderedDoc {
    marker: usize,
    first: usize,
    last: usize,
    /// The comment's own indent (columns): its rendering starts there.
    indent: usize,
    rows: std::rc::Rc<Vec<DocRow>>,
}

/// The fold markers' column, the gutter's last before the code (D-212).
const FOLD_W: f32 = 14.0;
/// A breakpoint's dot: in place of its line's number, right-aligned to
/// where numbers end (D-242, superseding D-168's column).
const BREAKPOINT_DOT: f32 = 12.0;
/// The number on the caret's line, lighter than the others (D-242).
const LINE_NUMBER_CURRENT: theme::Token = theme::LINE_NUMBER_CURRENT;
/// Line numbers are this much smaller than the text (D-242).
const NUMBER_SMALLER: f32 = 2.0;
/// How long the fold markers take to fade (D-242).
const GUTTER_FADE: f32 = theme::motion::GUTTER.as_secs_f32();
/// How long a number's breakpoint dot takes to show or go: three quarters
/// of the markers' (D-243).
const DOT_FADE: f32 = theme::motion::GUTTER_DOT.as_secs_f32();
/// How long the blame column takes to open or close (D-475).
const BLAME_SLIDE: f32 = theme::motion::BLAME.as_secs_f32();

/// At most this many sticky headers (RustRover's default).
const MAX_STICKY: usize = 5;
/// A selection's corners, where its outline turns outwards (D-245, as
/// RustRover's rounded selection).
const SELECTION_RADIUS: f32 = 3.0;
/// The last header's shadow reaches this far below it.
const STICKY_SHADOW: f32 = 8.0;

/// A field of the snippet or live template being filled in (D-083,
/// D-627): buffer markers where it occurs, the first typed in.
struct SessionField {
    markers: Vec<usize>,
    name: String,
    complete: bool,
    /// What it may be (`enum(…)`, D-644): a list to choose from on
    /// reaching it.
    choices: Vec<String>,
    compute: Option<snippet::Compute>,
    /// Typed in: its value no longer follows the others'.
    fixed: bool,
}

/// A snippet or live template being filled in: its fields, the ones Tab
/// stops at (in order), where it ends, and the stop the caret is at
/// (`stops.len()`: the end).
struct Session {
    fields: Vec<SessionField>,
    stops: Vec<usize>,
    end: usize,
    at: usize,
    /// A live template's (Enter goes on too, IntelliJ's), not a server's
    /// snippet.
    template: bool,
    /// The buffer's version its fields were last brought in line at.
    synced: u64,
}

impl Session {
    /// The marker of stop `i` (the end past the last).
    fn stop_marker(&self, i: usize) -> usize {
        match self.stops.get(i) {
            Some(&f) => self.fields[f].markers[0],
            None => self.end,
        }
    }
}

/// What the view looked like, for working out what an event changed.
#[derive(Clone, PartialEq)]
struct ViewState {
    version: u64,
    line_count: usize,
    caret_line: usize,
    sel_lines: Option<(usize, usize)>,
    /// Exact caret and selection (chars). Lines alone miss moves within a
    /// line: horizontal caret moves and selections along a line repainted
    /// nothing (D-067).
    caret: usize,
    sel: (usize, usize),
    scroll: (f32, f32),
    preedit: Option<Preedit>,
    hover: Option<usize>,
    link: Option<(usize, Range<usize>)>,
    /// Snippet fields (chars) and whether each is the current one.
    stops: Vec<(Range<usize>, bool)>,
    /// The horizontal scrollbar's row, if it shows (D-187).
    h_bar: Option<Rect>,
    /// The other carets (D-211): each one's selection and its lines.
    extra: Vec<((usize, usize), (usize, usize))>,
    /// Carets past their lines' ends stand at this column (D-213).
    virtual_col: Option<usize>,
    /// Rows the text takes (soft wrap can change them without a line
    /// count change, D-217).
    rows: usize,
    /// Each table's first line, rows and how it's laid out (D-1092): a
    /// cell typed wider moves its column's other rows.
    tables: std::rc::Rc<Vec<(usize, usize, u64)>>,
}

/// A background over a range (lines or chars) of a document.
pub type Background = (Range<usize>, Paint);

/// What pasting makes of the clipboard's text (D-804): `None` pastes it
/// as it is.
pub type PasteTransform = Box<dyn Fn(&str) -> Option<String>>;

/// How long the mouse rests on a blame annotation before its commit's
/// popup (D-662), as IntelliJ's tooltips.
pub const ANNOTATION_HOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(600);

pub struct EditorView {
    pub buffer: Buffer,
    pub path: Option<PathBuf>,
    diagnostics: Vec<EditorDiagnostic>,
    /// Every problem, of which `diagnostics` are those the level shows
    /// (D-590).
    all_diagnostics: Vec<EditorDiagnostic>,
    /// Of those, the language server's and the others' (D-622: a failed
    /// test's line), each set on its own.
    server_diagnostics: Vec<EditorDiagnostic>,
    extra_diagnostics: Vec<EditorDiagnostic>,
    problem_level: ProblemLevel,
    /// The problem whose stripe mark the mouse is on, and where its
    /// message was drawn (D-590).
    stripe_hover: Option<usize>,
    stripe_tip: Option<Rect>,
    /// The lens over the scrollbar (S23): the line it's centred on, and
    /// where it's drawn.
    lens: Option<(usize, Rect)>,
    /// A button floating at the top right of the text (S22: IntelliJ's
    /// Load Cargo Changes), and whether the mouse is on it.
    floating: Option<FloatingButton>,
    floating_hover: bool,
    floating_pressed: bool,
    floating_look: GlassLook,
    highlight: Highlighter,
    /// Styles for rows, pulled from `styles` when drawing (D-077),
    /// overriding `highlight`.
    line_spans: HashMap<usize, Vec<(Range<usize>, SpanStyle)>>,
    /// New styles were set: the next `restyle` repaints every visible
    /// row (D-235), not just rows whose kept styles changed.
    restyle_all: bool,
    styles: Option<std::rc::Rc<dyn LineStyles>>,
    /// Show the minimap (D-147).
    minimap: bool,
    /// Its blocks per line text (hashed with nothing else: a line's
    /// colours follow its text, until the styles change), with the styles
    /// generation they were pulled in; older ones are shown until pulled
    /// again, `MINI_RESTYLE_ROWS` a frame (D-205).
    mini_runs: HashMap<u64, (u64, MiniRuns)>,
    mini_generation: u64,
    /// The minimap's lines' text hashes, for one version of the text.
    mini_hashes: (u64, HashMap<usize, u64>),
    /// Dragging the minimap's slider: where in it it was grabbed.
    mini_grab: Option<f32>,
    mini_hover: bool,
    /// Blocks for sticky headers (D-141), and the headers last drawn:
    /// (line, top relative to the view).
    scopes: Option<std::rc::Rc<dyn Scopes>>,
    /// How long the mouse rests on a word before its docs are asked for
    /// (S19's setting); `None`: never.
    hover_delay: Option<std::time::Duration>,
    sticky_drawn: Vec<(usize, f32)>,
    /// Gutter icons by line (run markers, D-142), and clicks on them not
    /// yet taken by the owner.
    markers: Vec<(usize, oxide_render::Icon)>,
    marker_clicks: Vec<(usize, usize)>,
    /// The icon column's extra width, for lines with several (D-493).
    icons_w: f32,
    /// Tooltips for some of them, by line (D-482).
    marker_tips: Vec<((usize, usize), String)>,
    /// The gutter icon the keyboard is on (S21: Focus Gutter): its line
    /// and place on the line.
    gutter_focus: Option<(usize, usize)>,
    /// A right-click in the text, for the owner's context menu (D-244):
    /// where (window px).
    context_menu: Option<(f32, f32)>,
    /// A right-click on a sticky line since the last call (S19): its menu.
    sticky_menu: Option<(f32, f32)>,
    /// A click on the problems widget's level since the last call (S19).
    level_menu: Option<(f32, f32)>,
    /// Lines changed against version control (D-152), and the ones
    /// clicked (by index) for the owner.
    changes: Vec<ChangeMarker>,
    /// Lines' coverage (S14): the line (0-based), how covered, its hits.
    coverage: HashMap<usize, (Coverage, u64)>,
    /// The caret's variable's estimated lifetime (S23).
    lifetime: Option<Lifetime>,
    change_clicks: Vec<usize>,
    /// Backgrounds for a diff (D-153): whole lines (an empty range is a
    /// line between rows), and character ranges within them.
    line_bgs: Vec<(Range<usize>, Paint)>,
    char_bgs: Vec<(Range<usize>, Paint)>,
    /// Uses of the symbol at the caret (D-586), in order: each one's
    /// chars and whether it writes the symbol.
    usages: Vec<(Range<usize>, bool)>,
    /// Line numbers and the gutter (off for a plain text box, e.g. a
    /// commit message; D-154), and the hint shown while it's empty.
    gutter: bool,
    /// What the text shows besides itself (settings, D-589).
    visuals: Visuals,
    /// Lines with a separator over them (functions, D-589).
    separators: Vec<usize>,
    /// Saving strips trailing spaces (D-593): off every line or only the
    /// changed ones, and whether the carets' lines keep theirs.
    strip_on_save: Option<(bool, bool)>,
    /// EditorConfig's final newline and margin (S21).
    final_newline: Option<bool>,
    margin_override: Option<usize>,
    /// ⌘S is the owner's (Save All, with Actions on Save; D-593), not this
    /// editor's alone.
    owner_saves: bool,
    /// The editors' shared font zoom in points, changed by ⌘-wheel and
    /// pinch where `zoom_gestures` (D-589); the owner applies it.
    font_zoom: Option<std::rc::Rc<std::cell::Cell<f32>>>,
    placeholder: Option<String>,
    /// Blame annotations (D-156): a label per line (`None` for lines not
    /// committed yet), shown before the line numbers; their column's
    /// width, and the lines clicked for the owner.
    annotations: Option<Vec<Option<String>>>,
    /// Sticky lines at most (0: none) and whether the caret blinks
    /// (settings, D-160).
    sticky_max: usize,
    caret_blink: bool,
    /// ⌥-dragging a column selection: where it started (line, column).
    column_anchor: Option<(usize, usize)>,
    /// Column Selection Mode (⌘⇧8, D-213): ⇧-moves and drags select
    /// columns. The block's anchor and head cells while extending.
    column_mode: bool,
    column_block: Option<((usize, usize), (usize, usize))>,
    /// Collapsed folds (D-212): markers over the text each hides, from the
    /// end of its first line to the end of its last. The lines they hide,
    /// for the text version and folds they were worked out for.
    folds: Vec<usize>,
    fold_generation: u64,
    /// The hints over lines (D-481): each line's marker (its start, so
    /// they follow edits) and pieces; bumped when they change; each hinted
    /// line's pieces' x ranges from where they start, as last drawn (for
    /// the mouse); the piece under the mouse; pieces clicked since asked.
    line_hints: Vec<(usize, Vec<HintPart>)>,
    hint_generation: u64,
    hint_spans: std::cell::RefCell<HashMap<usize, Vec<(f32, f32)>>>,
    hint_hover: Option<(usize, usize)>,
    hint_clicks: Vec<(usize, usize)>,
    /// Tables (D-1092): the language's finder and what's shown of them,
    /// the tables laid out for a version, the marker under the mouse
    /// (its table's first line), and markers clicked since asked.
    table_finder: Option<table::TableFinder>,
    table_options: table::TableOptions,
    table_cache: std::cell::RefCell<Option<(u64, std::rc::Rc<table::Laid>)>>,
    table_hover: Option<(usize, table::TableMarker)>,
    table_clicks: Vec<table::TableClick>,
    /// The tables soft wrap last took in (their signatures).
    wrapped_tables: std::rc::Rc<Vec<(usize, usize, u64)>>,
    /// Collapsed folds shown as one labelled row instead of their first
    /// line ("⋯ 23 unchanged lines" in a diff, D-297), by fold marker.
    fold_labels: HashMap<usize, String>,
    /// Marks on the scrollbar's track over these lines (a diff's changes,
    /// D-297), under the error stripe's.
    stripe_marks: Vec<(Range<usize>, Paint)>,
    /// What the gutter shows for each line instead of its number (a
    /// unified diff's "old new" numbers, D-297).
    line_labels: Option<std::rc::Rc<Vec<String>>>,
    /// What `restyle_if_changed` last restyled for: (version, styles'
    /// generation).
    restyled_for: Option<(u64, u64)>,
    /// The scrollbar's track at the right (off for a diff's left pane,
    /// which scrolls with the right's, D-300).
    track: bool,
    /// Line backgrounds through the gutter too (a diff's panes, D-300).
    line_bgs_in_gutter: bool,
    /// Where vertical scrolling goes instead of scrolling this view (a
    /// diff's one scroll for both panes, D-300): added to, in px.
    scroll_sink: Option<std::rc::Rc<std::cell::Cell<f32>>>,
    /// The language server's folding ranges (D-214), by first line.
    fold_ranges: Vec<(usize, usize)>,
    /// The folding defaults were applied, or remembered folds stand for
    /// them (S21).
    defaults_folded: bool,
    /// Custom folding regions (D-590), for the text's version they were
    /// found in.
    regions: std::cell::RefCell<Option<(u64, Vec<Region>)>>,
    /// Doc comments shown rendered (D-215): markers over their lines; the
    /// renders of their Markdown by (its hash, columns); what colours code
    /// blocks in them; links clicked in them, for the owner.
    rendered: Vec<usize>,
    doc_renders: std::cell::RefCell<DocRenders>,
    doc_styler: Option<oxide_ui::kit::widgets::CodeStyler>,
    doc_link_clicks: Vec<String>,
    /// Where links were drawn in rendered doc comments (for clicks).
    doc_link_boxes: Vec<(Rect, String)>,
    /// Soft wrap (D-217): on or off, and its breaks for the current text
    /// and width (bumping `wrap_generation` when they change).
    soft_wrap: bool,
    wrap: Option<std::rc::Rc<oxide_text::WrapMap>>,
    wrap_generation: u64,
    /// Remembered folds waiting for the text's blocks, and how many draws
    /// they've waited.
    pending_folds: Vec<(usize, usize)>,
    pending_tries: u32,
    /// The mouse is over the gutter: blocks show their fold markers.
    gutter_hover: bool,
    /// Rows whose fold marker was drawn (repainted when the mouse leaves).
    fold_markers_drawn: Vec<Rect>,
    folded_cache: std::cell::RefCell<((u64, u64, usize), oxide_text::Folded)>,
    /// Each line's height (logical px; settings, D-160).
    line_h: f32,
    /// Debugging (D-167): breakpoints, clicks on line numbers (line, a
    /// right click), the line execution stopped on, and values shown at
    /// the end of lines.
    breakpoints: Vec<BreakpointMark>,
    /// Bookmarked lines (D-251), moved by edits as breakpoints are, each
    /// with its mnemonic if it has one (D-905).
    bookmarks: Vec<(usize, Option<char>)>,
    /// The language's comment syntax (D-251).
    comments: CommentTokens,
    /// What Extend/Shrink Selection and Move Statement do next, worked out
    /// from the syntax tree by the owner (D-251): the selection (chars),
    /// or the line blocks to swap. Taken when the action comes.
    pending_selection: Option<Range<usize>>,
    /// Enter sends rather than starting a line (a chat's composer, D-260;
    /// ⇧Enter still starts one); `submitted` until taken.
    submit_on_enter: bool,
    submitted: bool,
    /// Asked first on Paste; true if it took the clipboard (files or an
    /// image on a chat's prompt, D-285), and the text isn't pasted.
    on_paste: Option<Box<dyn FnMut() -> bool>>,
    /// What its language makes of pasted text (D-804): `None` pastes it
    /// as it is.
    paste_transform: Option<PasteTransform>,
    pending_swap: Option<(
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    )>,
    gutter_clicks: Vec<GutterClick>,
    /// Read-only (`read_only`), plain clicks for the owner, and whether the
    /// press being dragged has moved (D-181).
    read_only: bool,
    /// The last line may scroll up to the middle of the view (code); off,
    /// it stops at the bottom (a log, D-182).
    scroll_past_end: bool,
    /// The horizontal scrollbar (D-187); the vertical one is the track's.
    bars: Scrollbars,
    clicks: Vec<usize>,
    drag_moved: bool,
    /// A ⌥-press's place, and ⌥-clicks (pressed and let go without
    /// moving) since the owner last asked (S19: Quick Evaluate).
    alt_press: Option<usize>,
    alt_clicks: Vec<usize>,
    execution_line: Option<usize>,
    /// The execution line's number dragged (S22: Set Execution Point by
    /// dragging): from, and the line it's over now; and the lines it was
    /// let go on, for the owner.
    exec_drag: Option<(usize, usize)>,
    exec_moves: Vec<usize>,
    /// A breakpoint's dot dragged (S22, IntelliJ's): from its line, the
    /// line it's over, ⌥ held (a copy); and the moves let go, for the
    /// owner (from, to, copy).
    bp_drag: Option<(usize, usize, bool)>,
    bp_moves: Vec<(usize, usize, bool)>,
    /// The selection dragged (S22, IntelliJ's drag and drop of text):
    /// pressed in it, then moved; dropped in the text it moves (⌥ copies),
    /// dropped elsewhere it's the owner's (a watch).
    text_drag: Option<TextDrag>,
    text_drops: Vec<TextDrop>,
    /// A drag adding a selection to the others (S23): from a new caret
    /// (⌥⇧), or another rectangular block (⌥⇧⌘: the selections kept and
    /// its anchor cell).
    add_drag: Option<AddDrag>,
    debug_values: Vec<(usize, String)>,
    /// Each line's values in parts (S22): what each shows, its
    /// expression, and whether it changed since the last stop; where each
    /// was drawn, and those clicked since the last call.
    debug_parts: Vec<DebugValue>,
    value_clicks: Vec<(String, Rect)>,
    /// The related places of the error at the caret (S21), by start.
    related: Vec<RelatedMark>,
    /// Markers over pasted code (D-601), for `take_pasted`.
    pasted: Vec<usize>,
    /// The text pasted since last taken (S23), for `take_pasted_text`.
    pasted_text: Vec<String>,
    annotation_w: f32,
    /// The blame column at its full width, how far it's open (0 to 1,
    /// linear in time), and whether it's opening (D-475): it slides open
    /// and its labels fade in over the end, then the reverse.
    annotation_full: f32,
    /// Its widest label's characters, and a character's width in the
    /// numbers' size (measured with the text's, `measure_cell`).
    annotation_chars: usize,
    number_cw: f32,
    /// Its move (D-487): how open it was when the move began, and how far
    /// through the move it is (0 to 1, linear in time). Each move eases out
    /// from where it was to where it's going, opening or closing, so it
    /// settles gently at either end; reversed midway, a new move starts
    /// from where it is.
    annotation_from: f32,
    annotation_p: f32,
    annotation_open: bool,
    annotation_clicks: Vec<usize>,
    /// Each line's commit (to light up the hovered commit's lines) and
    /// age (0 newest to 1 oldest: a fainter background), the line hovered
    /// and since when, and right-clicks for the owner's menu (D-662).
    annotation_keys: Vec<Option<u32>>,
    annotation_ages: Vec<Option<f32>>,
    annotation_hover: Option<(usize, Instant)>,
    annotation_menus: Vec<(usize, (f32, f32))>,
    style: TextStyle,
    pub scroll_y: f32,
    pub scroll_x: f32,
    momentum: Momentum,
    /// What pixel snapping dropped from the wheel's last steps (D-140).
    wheel_rest: oxide_ui::anim::SubpixelRest,
    /// Shaped lines by content hash, at `cache_scale`.
    lines: HashMap<u64, ShapedLine>,
    /// Shaped line numbers by (line, on the caret's line).
    numbers: HashMap<(usize, bool), ShapedLine>,
    /// The line whose number the mouse is over (a breakpoint's dot shows
    /// there, D-242), and the dots fading in or out: (line, how shown).
    number_hover: Option<usize>,
    dot_fades: Vec<(usize, f32)>,
    /// The fold markers' fade with the gutter hover (0 to 1, D-242).
    fold_shown: f32,
    cache_scale: f32,
    /// Width of one monospace cell, logical px.
    char_w: f32,
    preedit: Option<Preedit>,
    bounds: Rect,
    clipboard: Option<arboard::Clipboard>,
    /// Caret rectangle from the last paint (logical px), for IME placement.
    pub caret_rect: Rect,
    pub status: Option<String>,
    /// Caret blink phase starts here; reset by input so the caret is solid
    /// while typing.
    blink_epoch: Instant,
    /// Last mouse position over the editor (for diagnostic tooltips).
    mouse: Option<(f32, f32)>,
    /// Diagnostic hitboxes from the last paint: (underline rect, index).
    diag_hitboxes: Vec<(Rect, usize)>,
    /// Diagnostic whose tooltip is showing, and where it was drawn.
    hover: Option<usize>,
    /// The problem F2 went to (D-584): its tooltip shows while the caret
    /// and text stay as F2 left them. (Its index, the caret, the version.)
    problem_shown: Option<(usize, usize, u64)>,
    tooltip_rect: Option<Rect>,
    /// The caret line's blame (D-1152): its line and text, drawn after it
    /// when `Visuals::after_caret_line` says so.
    caret_blame: Option<(usize, String)>,
    /// Where it was last drawn: its row and its span from `text_x()`, for
    /// the mouse over it.
    caret_blame_span: Option<(usize, f32, f32)>,
    /// Since when the mouse has been over it.
    caret_blame_hover: Option<Instant>,
    dragging: bool,
    /// Dragging the scrollbar thumb: where in the thumb it was grabbed.
    thumb_grab: Option<f32>,
    /// Scroll the caret to the top third on the next draw (`go_to`).
    center_caret: bool,
    /// ⌘ held over a word that resolves: (line, byte columns), underlined
    /// as a link (⌘-click goes to its declaration).
    link: Option<(usize, Range<usize>)>,
    /// ⌘ held over a word not yet known to resolve: (line, byte columns,
    /// its chars). Whoever knows the language confirms it (`confirm_link`).
    link_candidate: Option<(usize, Range<usize>, Range<usize>)>,
    /// A snippet or live template being filled in (D-083, D-627).
    snippet: Option<Session>,
    /// Reaching a `complete()` field asks for completion (D-627).
    wants_completion: bool,
    /// The choices of the live template field just reached (D-644).
    wants_choices: Vec<String>,
    /// Space held back for a live template (D-643).
    space_expansion: bool,
    /// Hover docs (D-085): the word under the mouse (chars) and since when
    /// the mouse has rested there; the char last asked about.
    hover_word: Option<(Range<usize>, Instant)>,
    hover_asked: Option<usize>,
    /// Inlay hints (D-101), each held by a buffer marker so it follows
    /// edits until fresh ones arrive.
    inlays: Vec<(usize, Inlay)>,
    /// Hints from elsewhere than the language server (D-720: a manifest's
    /// versions), each held by a marker too, shown with its.
    extra_inlays: Vec<(usize, Inlay)>,
    /// `inlays_by_line`, for the text version it was made for: drawing
    /// looks up each row's hints there, not by placing every hint for
    /// every row (D-204).
    inlay_index: std::cell::RefCell<Option<(u64, InlaysByLine)>>,
    /// The most hint characters on one line (for horizontal scrolling).
    inlay_extra: usize,
    /// Find in file (D-115): every match (chars, sorted), highlighted
    /// under the text.
    search: Vec<Range<usize>>,
    /// Spoken words coming into focus (D-1798490788), and when the next
    /// frame of it is due.
    arriving: Vec<Arriving>,
    arriving_due: Option<Instant>,
}

/// A spoken word on its way into focus.
struct Arriving {
    /// Its chars, held by a buffer marker.
    marker: usize,
    begins: Instant,
    /// Drawn sharp once, a last frame asked for to be rid of the blur
    /// around it.
    sharp: bool,
}

/// A row with words arriving on it, painted once all rows are (their blur
/// reaches past the row's own clip).
struct ArrivingRow {
    line: ShapedLine,
    at: (f32, f32),
    /// The part of the line on this row (physical px).
    shown: Range<f32>,
    /// Each word's span (physical px), opacity and blur.
    words: Vec<(Range<f32>, f32, f32)>,
}

/// How long the mouse rests on a word before its docs are asked for.
pub const HOVER_DELAY: std::time::Duration = oxide_ui::theme::motion::HOVER_DELAY;

fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn hash_with_spans(s: &str, spans: &[(Range<usize>, SpanStyle)]) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    for (r, st) in spans {
        r.hash(&mut h);
        let c = st.color;
        for v in [c.r, c.g, c.b, c.a] {
            v.to_bits().hash(&mut h);
        }
        [st.bold, st.italic, st.underline, st.strikethrough].hash(&mut h);
    }
    h.finish()
}

impl EditorView {
    /// Rows currently on screen (from the last layout or event).
    pub fn visible_lines(&self) -> Range<usize> {
        let rows = self.row_count();
        let first = ((self.scroll_y / self.line_h) as usize).min(rows);
        let last = (((self.scroll_y + self.bounds.h) / self.line_h) as usize + 1).min(rows);
        let n = self.buffer.line_count();
        if first >= last {
            let l = self.line_of_row(first).min(n);
            return l..l;
        }
        self.line_of_row(first).min(n)..(self.line_of_row(last - 1) + 1).min(n)
    }

    /// Lines hidden in collapsed folds (D-212), worked out again when the
    /// text or the folds change.
    fn folded(&self) -> std::cell::Ref<'_, oxide_text::Folded> {
        let key = (
            self.buffer.version(),
            self.fold_generation + (self.wrap_generation << 32) + (self.hint_generation << 48),
            self.doc_cols(),
        );
        if self.folded_cache.borrow().0 != key {
            let mut regions: Vec<oxide_text::Region> = self
                .folds
                .iter()
                .filter_map(|&m| {
                    let r = self.buffer.marker(m)?;
                    let first = self.buffer.char_to_line_col(r.start).0;
                    let last = self.buffer.char_to_line_col(r.end).0;
                    (last > first).then_some(oxide_text::Region {
                        line: first,
                        hide: last - first,
                        extra: 0,
                        opaque: false,
                        above: 0,
                    })
                })
                .collect();
            // Rendered doc comments: their lines become their rendering's
            // rows (D-215).
            for d in self.rendered_docs() {
                regions.push(oxide_text::Region {
                    line: d.first,
                    hide: d.last - d.first,
                    extra: d.rows.len().saturating_sub(1),
                    opaque: true,
                    above: 0,
                });
            }
            // Hints over lines: a row before each one's text (D-481).
            let mut hinted = HashSet::new();
            for (m, _) in &self.line_hints {
                if let Some(r) = self.buffer.marker(*m) {
                    let line = self.buffer.char_to_line_col(r.start).0;
                    hinted.insert(line);
                    regions.push(oxide_text::Region {
                        line,
                        above: 1,
                        ..oxide_text::Region::default()
                    });
                }
            }
            // A table's column markers: a row over it (D-1092), shared
            // with any hints there.
            if let Some(laid) = self.tables().filter(|l| l.options.markers) {
                for &line in laid.bars.keys() {
                    if hinted.insert(line) {
                        regions.push(oxide_text::Region {
                            line,
                            above: 1,
                            ..oxide_text::Region::default()
                        });
                    }
                }
            }
            // Soft wrap: a line's later rows (D-217).
            if let Some(w) = &self.wrap {
                regions.extend(w.wrapped().map(|(line, extra)| oxide_text::Region {
                    line,
                    hide: 0,
                    extra,
                    opaque: false,
                    above: 0,
                }));
            }
            let mut folded = oxide_text::Folded::from_regions(regions);
            if let Some(w) = &self.wrap {
                folded = folded.with_wrap(w.clone());
            }
            *self.folded_cache.borrow_mut() = (key, folded);
        }
        std::cell::Ref::map(self.folded_cache.borrow(), |(_, f)| f)
    }

    // ── Folding (D-212) ─────────────────────────────────────────────────

    /// The fold markers' column width: editors whose text has blocks.
    fn fold_w(&self) -> f32 {
        if self.gutter && self.scopes.is_some() && self.visuals.fold_arrows != FoldArrows::Off {
            FOLD_W
        } else {
            0.0
        }
    }

    /// How shown the fold arrows of blocks that can fold are: always
    /// (S23), else as the gutter hover's fade has them.
    fn fold_opacity(&self) -> f32 {
        if self.visuals.fold_arrows == FoldArrows::Always {
            1.0
        } else {
            self.fold_shown
        }
    }

    /// A line's fold marker cell.
    fn fold_rect(&self, line: usize) -> Rect {
        let x = self.bounds.x + self.gutter_width() - self.fold_w() - 1.0;
        let y = self.bounds.y + self.row_of(line) as f32 * self.line_h - self.scroll_y;
        Rect::new(x, y, self.fold_w(), self.line_h)
    }

    /// The blocks that can fold, starting on `lines`: the syntax tree's,
    /// plus the language server's folding ranges starting elsewhere (D-214).
    fn blocks_in(&self, lines: Range<usize>) -> Vec<(usize, usize)> {
        let mut out = match &self.scopes {
            Some(sc) => sc.blocks_in(&self.buffer.rope(), lines.clone()),
            None => Vec::new(),
        };
        let n = self.buffer.line_count();
        // Custom regions (D-590).
        for r in self.custom_regions() {
            if lines.contains(&r.first) && !out.iter().any(|o| o.0 == r.first) {
                out.push((r.first, r.last));
            }
        }
        let from = self.fold_ranges.partition_point(|r| r.0 < lines.start);
        for &(a, b) in self.fold_ranges[from..]
            .iter()
            .take_while(|r| r.0 < lines.end)
        {
            if b < n && !out.iter().any(|o| o.0 == a) {
                out.push((a, b));
            }
        }
        out.sort_unstable();
        out
    }

    /// The file's custom folding regions (D-590): `region` / `endregion`
    /// comments (and `#region`, `<editor-fold>`), found again when the
    /// text changes.
    pub fn custom_regions(&self) -> Vec<Region> {
        let version = self.buffer.version();
        if let Some((v, r)) = &*self.regions.borrow()
            && *v == version
        {
            return r.clone();
        }
        let rope = self.buffer.rope();
        let found = find_regions(
            rope.lines().map(|l| l.to_string()),
            self.comments.line.as_deref(),
        );
        drop(rope);
        *self.regions.borrow_mut() = Some((version, found.clone()));
        found
    }

    /// Bumped whenever the folds change (for remembering them).
    pub fn fold_generation(&self) -> u64 {
        self.fold_generation
    }

    /// The collapsed folds' lines, (first, last), in order.
    pub fn collapsed_lines(&self) -> Vec<(usize, usize)> {
        self.collapsed().iter().map(|f| (f.1, f.2)).collect()
    }

    /// Folds remembered for this file (D-214): collapsed once the text's
    /// blocks are known, those that still match one.
    pub fn restore_folds(&mut self, folds: Vec<(usize, usize)>) {
        // Remembered folds stand for the defaults (S21).
        self.defaults_folded |= !folds.is_empty();
        self.pending_folds = folds;
        self.pending_tries = 0;
    }

    /// Fold these by default (S21: Code Folding's options), once, the
    /// first time a file's ranges arrive, unless it has remembered folds
    /// or the caret is inside one.
    pub fn fold_by_default(&mut self, ranges: &[(usize, usize)]) {
        if self.defaults_folded {
            return;
        }
        self.defaults_folded = true;
        let caret = self.buffer.char_to_line_col(self.buffer.caret()).0;
        for &(a, b) in ranges {
            if !(a < caret && caret <= b) {
                self.collapse(a, b);
            }
        }
    }

    /// Apply remembered folds once blocks are known (a parse may still be
    /// coming). True if any collapsed.
    fn apply_pending_folds(&mut self) -> bool {
        if self.pending_folds.is_empty() {
            return false;
        }
        let lo = self.pending_folds.iter().map(|f| f.0).min().unwrap_or(0);
        let hi = self.pending_folds.iter().map(|f| f.0).max().unwrap_or(0);
        let blocks = self.blocks_in(lo..hi + 1);
        self.pending_tries += 1;
        if blocks.is_empty() {
            // Not parsed yet: try again later, for a while.
            if self.pending_tries > 600 {
                self.pending_folds.clear();
            }
            return false;
        }
        let folds = std::mem::take(&mut self.pending_folds);
        let before = self.fold_generation;
        for (a, b) in folds {
            if blocks.contains(&(a, b)) {
                self.collapse(a, b);
            }
        }
        self.open_folds_at_carets();
        self.fold_generation != before
    }

    /// The language server's folding ranges, by first line (D-214).
    pub fn set_fold_ranges(&mut self, ranges: Vec<(usize, usize)>) {
        self.fold_ranges = ranges;
    }

    /// The collapsed folds that are still there: (marker, first line, last
    /// line), by first line.
    fn collapsed(&self) -> Vec<(usize, usize, usize)> {
        let mut out: Vec<(usize, usize, usize)> = self
            .folds
            .iter()
            .filter_map(|&m| {
                let r = self.buffer.marker(m)?;
                let first = self.buffer.char_to_line_col(r.start).0;
                let last = self.buffer.char_to_line_col(r.end).0;
                (last > first).then_some((m, first, last))
            })
            .collect();
        out.sort_by_key(|f| f.1);
        out
    }

    /// Collapse lines `first..=last`: `first` stays, with a placeholder.
    pub fn collapse(&mut self, first: usize, last: usize) {
        let n = self.buffer.line_count();
        if last <= first || last >= n || self.collapsed().iter().any(|f| f.1 == first) {
            return;
        }
        let rope_end = |l: usize| self.buffer.line_col_to_char(l, self.buffer.line_len(l));
        let (start, end) = (rope_end(first), rope_end(last));
        let m = self.buffer.add_marker(start..end);
        self.folds.push(m);
        self.fold_generation += 1;
    }

    /// Expand the fold starting on `line`. False if there's none.
    pub fn expand(&mut self, line: usize) -> bool {
        let Some((m, ..)) = self.collapsed().into_iter().find(|f| f.1 == line) else {
            return false;
        };
        self.drop_fold(m);
        true
    }

    /// Collapse lines `first..=last` into one row showing `label` rather
    /// than the first line (D-297); a click on it expands it.
    pub fn collapse_labeled(&mut self, first: usize, last: usize, label: String) {
        self.collapse(first, last);
        if let Some(&(m, ..)) = self.collapsed().iter().find(|f| f.1 == first) {
            self.fold_labels.insert(m, label);
        }
    }

    /// The labelled fold starting on `line`, if collapsed: its label.
    pub fn fold_label(&self, line: usize) -> Option<&str> {
        if self.fold_labels.is_empty() {
            return None;
        }
        let (m, ..) = self.collapsed().into_iter().find(|f| f.1 == line)?;
        self.fold_labels.get(&m).map(String::as_str)
    }

    /// Marks on the scrollbar's track over lines (D-297). The track's
    /// rect to repaint if they changed.
    pub fn set_stripe_marks(&mut self, marks: Vec<(Range<usize>, Paint)>) -> Option<Rect> {
        if marks == self.stripe_marks {
            return None;
        }
        self.stripe_marks = marks;
        Some(self.track_rect())
    }

    /// Labels the gutter shows instead of line numbers, one per line
    /// (D-297); `None` for numbers.
    pub fn set_line_labels(&mut self, labels: Option<std::rc::Rc<Vec<String>>>) {
        self.line_labels = labels;
        self.numbers.clear();
    }

    /// What the gutter shows for `line`: its label, else its number.
    pub fn number_text(&self, line: usize) -> String {
        match &self.line_labels {
            Some(l) => l.get(line).cloned().unwrap_or_default(),
            None => (line + 1).to_string(),
        }
    }

    fn drop_fold(&mut self, m: usize) {
        self.fold_labels.remove(&m);
        self.folds.retain(|&f| f != m);
        self.buffer.remove_marker(m);
        self.fold_generation += 1;
    }

    /// Expand every fold.
    pub fn expand_all(&mut self) {
        for m in std::mem::take(&mut self.folds) {
            self.buffer.remove_marker(m);
        }
        self.fold_labels.clear();
        self.fold_generation += 1;
    }

    /// Forget folds whose text went (their lines merged into one).
    fn prune_folds(&mut self) {
        if !self.rendered.is_empty() {
            let live: Vec<usize> = self.rendered_docs().iter().map(|d| d.marker).collect();
            let dead: Vec<usize> = self
                .rendered
                .iter()
                .copied()
                .filter(|m| !live.contains(m))
                .collect();
            for m in dead {
                self.unrender_doc(m);
            }
        }
        let live: Vec<usize> = self.collapsed().iter().map(|f| f.0).collect();
        let dead: Vec<usize> = self
            .folds
            .iter()
            .copied()
            .filter(|m| !live.contains(m))
            .collect();
        for m in dead {
            self.drop_fold(m);
        }
    }

    /// Expand any fold a caret is inside (a search, a go-to, an edit put
    /// it there). True if one opened.
    fn open_folds_at_carets(&mut self) -> bool {
        if self.folds.is_empty() && self.rendered.is_empty() {
            return false;
        }
        let lines: Vec<usize> = self
            .buffer
            .selections()
            .iter()
            .map(|c| {
                self.buffer
                    .char_to_line_col(c.head.min(self.buffer.len_chars()))
                    .0
            })
            .collect();
        let inside: Vec<usize> = self
            .collapsed()
            .into_iter()
            .filter(|&(_, first, last)| lines.iter().any(|&l| l > first && l <= last))
            .map(|f| f.0)
            .collect();
        for m in &inside {
            self.drop_fold(*m);
        }
        // A rendered doc comment a caret went into shows as text (D-215).
        let docs: Vec<usize> = self
            .rendered_docs()
            .into_iter()
            .filter(|d| lines.iter().any(|&l| (d.first..=d.last).contains(&l)))
            .map(|d| d.marker)
            .collect();
        for m in &docs {
            self.unrender_doc(*m);
        }
        !inside.is_empty() || !docs.is_empty()
    }

    // ── Soft wrap (D-217) ───────────────────────────────────────────────

    /// Wrap long lines at the editor's width (View ▸ Soft-Wrap).
    pub fn set_soft_wrap(&mut self, on: bool) {
        if self.soft_wrap != on {
            self.soft_wrap = on;
            self.scroll_x = 0.0;
            self.sync_wrap();
        }
    }

    pub fn soft_wrap(&self) -> bool {
        self.soft_wrap
    }

    /// Columns soft wrap breaks lines at: the text's width.
    fn wrap_cols(&self) -> usize {
        if self.char_w <= 0.0 {
            return 80;
        }
        (((self.text_viewport_width() - self.char_w) / self.char_w) as usize).max(20)
    }

    /// Bring the breaks up to date: all of them for a new width (only lines
    /// longer than it are looked at), else the lines edits touched since.
    fn sync_wrap(&mut self) {
        if !self.soft_wrap {
            if self.wrap.take().is_some() {
                self.wrap_generation += 1;
            }
            return;
        }
        let cols = self.wrap_cols();
        let tab = self.buffer.format().indent.width.max(1);
        let dirty = self.buffer.take_wrap_dirty();
        let n = self.buffer.line_count();
        match &mut self.wrap {
            Some(w) if w.cols == cols => {
                let Some(d) = dirty else {
                    return;
                };
                let len = self.buffer.len_chars();
                let a = self.buffer.char_to_line_col(d.start.min(len)).0;
                let b = self.buffer.char_to_line_col(d.end.min(len)).0;
                let delta = n as isize - w.line_count() as isize;
                let old_end = ((b + 1) as isize - delta).max(a as isize) as usize;
                let buffer = &self.buffer;
                std::rc::Rc::make_mut(w).replace(
                    a..old_end,
                    a..b + 1,
                    |i| buffer.line_len(i) > cols,
                    |i| buffer.line(i),
                    tab,
                );
                self.wrap_tables(Some(a..b + 1));
            }
            _ => {
                let long: Vec<bool> = self
                    .buffer
                    .with_line_lengths(|lens| lens.iter().map(|&l| l as usize > cols).collect());
                let buffer = &self.buffer;
                self.wrap = Some(std::rc::Rc::new(oxide_text::WrapMap::new(
                    cols,
                    n,
                    |i| long.get(i).copied().unwrap_or(false),
                    |i| buffer.line(i),
                    tab,
                )));
                self.wrapped_tables = Default::default();
                self.wrap_tables(None);
            }
        }
        self.wrap_generation += 1;
    }

    /// Tables' rows kept whole, never soft-wrapped (D-1096): those laid
    /// out anew since last wrapped and those touching `edited`; the lines
    /// of tables gone wrapped again as text.
    fn wrap_tables(&mut self, edited: Option<Range<usize>>) {
        let laid = self.tables();
        let now = laid
            .as_ref()
            .map(|l| l.signature.clone())
            .unwrap_or_default();
        let old = std::mem::replace(&mut self.wrapped_tables, now.clone());
        let gone: Vec<Range<usize>> = old
            .iter()
            .filter(|t| !now.contains(t))
            .map(|t| t.0..t.0 + t.1)
            .collect();
        let whole: Vec<Range<usize>> = now
            .iter()
            .filter(|t| {
                !old.contains(t)
                    || edited
                        .as_ref()
                        .is_some_and(|e| e.start < t.0 + t.1 && t.0 < e.end)
            })
            .map(|t| t.0..t.0 + t.1)
            .collect();
        if gone.is_empty() && whole.is_empty() {
            return;
        }
        let tab = self.buffer.format().indent.width.max(1);
        let buffer = &self.buffer;
        let Some(w) = self.wrap.as_mut() else {
            return;
        };
        let w = std::rc::Rc::make_mut(w);
        // Gone first: a table that changed shape is in both.
        for r in gone {
            w.rewrap(r, |i| buffer.line(i), tab);
        }
        for r in whole {
            w.keep_whole(r);
        }
    }

    /// Row `sub` of a wrapped line: its first and end char columns, its
    /// indent (columns) and whether it's the line's last row.
    fn wrap_segment(&self, line: usize, sub: usize) -> Option<(usize, usize, usize, bool)> {
        let w = self.wrap.as_ref()?;
        let breaks = w.breaks(line);
        if breaks.is_empty() {
            return None;
        }
        let (start, end) = w.segment(line, sub, self.buffer.line_len(line));
        let indent = if sub > 0 { w.indent(line) } else { 0 };
        Some((start, end, indent, sub == breaks.len()))
    }

    /// The row of `line` (0 its first) char column `col` is on, wrapped.
    fn wrap_sub(&self, line: usize, col: usize) -> usize {
        self.wrap.as_ref().map_or(0, |w| w.sub_of(line, col))
    }

    // ── Rendered doc comments (D-215) ────────────────────────────────

    /// Columns a rendered doc comment wraps to: the text's width.
    fn doc_cols(&self) -> usize {
        if self.char_w <= 0.0 {
            return 80;
        }
        ((self.text_viewport_width() / self.char_w) as usize).max(20)
    }

    /// Colour code blocks in rendered doc comments (the syntax layer
    /// knows the languages).
    pub fn set_doc_styler(&mut self, styler: oxide_ui::kit::widgets::CodeStyler) {
        self.doc_styler = Some(styler);
    }

    /// Links clicked in rendered doc comments since the last call.
    pub fn take_doc_link_clicks(&mut self) -> Vec<String> {
        std::mem::take(&mut self.doc_link_clicks)
    }

    /// The doc comments touching `lines`: (first, last, Markdown).
    fn doc_blocks_in(&self, lines: Range<usize>) -> Vec<(usize, usize, String)> {
        match &self.scopes {
            Some(sc) => sc.doc_blocks_in(&self.buffer.rope(), lines),
            None => Vec::new(),
        }
    }

    /// The rendered doc comments still there, in order.
    fn rendered_docs(&self) -> Vec<RenderedDoc> {
        let cols = self.doc_cols();
        let mut out: Vec<RenderedDoc> = self
            .rendered
            .iter()
            .filter_map(|&m| {
                let r = self.buffer.marker(m)?;
                let first = self.buffer.char_to_line_col(r.start).0;
                let (a, b, md) = self
                    .doc_blocks_in(first..first + 1)
                    .into_iter()
                    .find(|d| d.0 == first)?;
                let indent = self
                    .buffer
                    .line(a)
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count();
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                md.hash(&mut h);
                let key = (h.finish(), cols.saturating_sub(indent + 2));
                let rows = self
                    .doc_renders
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| {
                        std::rc::Rc::new(oxide_ui::kit::widgets::render_rows(
                            &md,
                            self.doc_styler.as_ref(),
                            key.1,
                        ))
                    })
                    .clone();
                Some(RenderedDoc {
                    marker: m,
                    first: a,
                    last: b,
                    indent,
                    rows,
                })
            })
            .collect();
        out.sort_by_key(|d| d.first);
        out
    }

    /// Show the doc comment on `first..=last` rendered; carets on it go to
    /// the line after (or before) it.
    fn render_doc(&mut self, first: usize, last: usize) {
        if self.rendered_docs().iter().any(|d| d.first == first) {
            return;
        }
        let start = self.buffer.line_col_to_char(first, 0);
        let end = self
            .buffer
            .line_col_to_char(last, self.buffer.line_len(last));
        let m = self.buffer.add_marker(start..end);
        self.rendered.push(m);
        self.fold_generation += 1;
        let caret = self.buffer.char_to_line_col(self.buffer.caret()).0;
        if (first..=last).contains(&caret) {
            let to = if last + 1 < self.buffer.line_count() {
                let indent = self
                    .buffer
                    .line(last + 1)
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count();
                self.buffer.line_col_to_char(last + 1, indent)
            } else {
                start.saturating_sub(1)
            };
            self.buffer.set_caret(to, false);
        }
    }

    fn unrender_doc(&mut self, m: usize) {
        self.rendered.retain(|&r| r != m);
        self.buffer.remove_marker(m);
        self.fold_generation += 1;
    }

    /// Toggle Rendered View (⌃⌥Q): the doc comment the caret is in, or the
    /// rendered one just above the caret's line (its item's).
    fn toggle_rendered_doc(&mut self) -> bool {
        let line = self.buffer.char_to_line_col(self.buffer.caret()).0;
        if let Some(d) = self
            .rendered_docs()
            .into_iter()
            .find(|d| d.last + 1 == line || (d.first..=d.last).contains(&line))
        {
            self.unrender_doc(d.marker);
            return true;
        }
        match self
            .doc_blocks_in(line..line + 1)
            .into_iter()
            .find(|d| (d.0..=d.1).contains(&line))
        {
            Some((a, b, _)) => {
                self.render_doc(a, b);
                true
            }
            None => false,
        }
    }

    /// Render every doc comment in the file, or, if any is rendered, show
    /// them all as text again.
    fn toggle_all_rendered_docs(&mut self) -> bool {
        if !self.rendered.is_empty() {
            for m in self.rendered.clone() {
                self.unrender_doc(m);
            }
            return true;
        }
        let n = self.buffer.line_count();
        let blocks = self.doc_blocks_in(0..n);
        if blocks.is_empty() {
            return false;
        }
        for (a, b, _) in blocks {
            self.render_doc(a, b);
        }
        true
    }

    /// A press on a doc comment's gutter icon (render it, or show it as
    /// text), or on a rendered one: a link opens (through the owner),
    /// anything else does nothing; no caret goes there (D-215).
    fn doc_click(&mut self, pos: (f32, f32)) -> bool {
        if self.scopes.is_none() || !self.gutter && self.rendered.is_empty() {
            return false;
        }
        if !contains(&self.content_rect(), pos) {
            return false;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        if row >= self.row_count() {
            return false;
        }
        let (line, sub) = self.folded().locate(row);
        let m = self.marker_rect(line);
        let on_icon = self.gutter && pos.0 >= m.x - 2.0 && pos.0 < m.x + m.w + 2.0;
        if let Some(d) = self.rendered_docs().into_iter().find(|d| d.first == line) {
            if on_icon && sub == 0 {
                self.unrender_doc(d.marker);
            } else if let Some((_, url)) = self
                .doc_link_boxes
                .iter()
                .find(|(r, _)| contains(r, pos))
                .cloned()
            {
                self.doc_link_clicks.push(url);
            }
            return true;
        }
        if on_icon
            && !self.markers.iter().any(|(l, _)| *l == line)
            && let Some((a, b, _)) = self
                .doc_blocks_in(line..line + 1)
                .into_iter()
                .find(|d| d.0 == line)
        {
            self.render_doc(a, b);
            return true;
        }
        false
    }

    /// A press on a fold marker or a placeholder: fold or unfold there.
    /// True if it did.
    fn fold_click(&mut self, pos: (f32, f32)) -> bool {
        // A labelled fold's row (a diff's unchanged lines, D-297): a click
        // anywhere on it opens it.
        if !self.fold_labels.is_empty() && contains(&self.content_rect(), pos) {
            let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
            if row < self.row_count() {
                let line = self.line_of_row(row);
                if self.fold_label(line).is_some() {
                    return self.expand(line);
                }
            }
        }
        let fw = self.fold_w();
        if fw == 0.0 || !contains(&self.content_rect(), pos) {
            return false;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        if row >= self.row_count() {
            return false;
        }
        let line = self.line_of_row(row);
        let r = self.fold_rect(line);
        if pos.0 >= r.x && pos.0 < r.x + r.w {
            if self.expand(line) {
                return true;
            }
            let Some(&(a, b)) = self.blocks_in(line..line + 1).iter().find(|b| b.0 == line) else {
                return false;
            };
            self.collapse(a, b);
            // A caret it hid goes to the fold's first line.
            let caret = self.buffer.char_to_line_col(self.buffer.caret()).0;
            if caret > a && caret <= b {
                let end = self.buffer.line_col_to_char(a, self.buffer.line_len(a));
                self.buffer.set_caret(end, false);
            }
            return true;
        }
        // On a collapsed line's placeholder: from its opening delimiter
        // (in the chip, D-216), else past the line's end.
        let text = self.buffer.line(line);
        let head = text.trim_end();
        let col = match head.chars().last() {
            Some('{' | '(' | '[') => head.chars().count() - 1,
            _ => self.buffer.line_len(line),
        };
        let end = self.char_rect(self.buffer.line_col_to_char(line, col));
        pos.0 >= end.x && self.collapsed().iter().any(|f| f.1 == line) && self.expand(line)
    }

    /// The line numbers' text style: the editor's, 2 px smaller (D-242).
    pub fn number_style(&self) -> oxide_render::TextStyle {
        let mut st = self.style.clone();
        st.size = (st.size - NUMBER_SMALLER).max(6.0);
        st
    }

    /// A line's number cell (window px): where its number or dot goes.
    fn number_rect(&self, line: usize) -> Rect {
        let b = self.bounds;
        let x = b.x + self.annotation_w;
        let right = b.x + self.gutter_width() - self.fold_w() - self.number_right();
        let y = b.y + self.row_of(line) as f32 * self.line_h - self.scroll_y;
        Rect::new(x, y, (right - x + 1.0).max(0.0), self.line_h)
    }

    /// The number the mouse is over: its dot fades in, the last one's
    /// out (D-242).
    fn set_number_hover(&mut self, cx: &mut EventCx, line: Option<usize>) {
        if line == self.number_hover {
            return;
        }
        self.number_hover = line;
        if let Some(l) = line
            && !self.dot_fades.iter().any(|f| f.0 == l)
        {
            self.dot_fades.push((l, 0.0));
        }
        cx.request_animation();
    }

    /// A frame of the gutter's fades (D-242): the hover dots and the fold
    /// markers, each repainting its cells. Whether any's still moving.
    fn step_gutter_fades(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let toward = |v: f32, target: f32, over: f32| {
            let step = dt / over;
            if v < target {
                (v + step).min(target)
            } else {
                (v - step).max(target)
            }
        };
        let mut moving = false;
        let hover = self.number_hover;
        let mut fades = std::mem::take(&mut self.dot_fades);
        for f in &mut fades {
            let target = if Some(f.0) == hover { 1.0 } else { 0.0 };
            if f.1 != target {
                f.1 = toward(f.1, target, DOT_FADE);
                moving |= f.1 != target;
                cx.set_needs_display_in(self.number_rect(f.0));
            }
        }
        fades.retain(|f| f.1 > 0.0 || Some(f.0) == hover);
        self.dot_fades = fades;
        let always = self.visuals.fold_arrows == FoldArrows::Always;
        let target = if self.gutter_hover || always {
            1.0
        } else {
            0.0
        };
        if self.fold_shown != target {
            self.fold_shown = toward(self.fold_shown, target, GUTTER_FADE);
            moving |= self.fold_shown != target;
            let lines = self.visible_lines();
            for (a, _) in self.blocks_in(lines.clone()) {
                cx.set_needs_display_in(self.fold_rect(a));
            }
            for (a, ..) in self.doc_blocks_in(lines) {
                cx.set_needs_display_in(self.marker_rect(a));
            }
        }
        moving
    }

    /// The mouse went over the gutter or left it: blocks' fold markers
    /// show or hide (each marker's cell repainted, not the column).
    fn set_gutter_hover(&mut self, cx: &mut EventCx, over: bool) {
        if over == self.gutter_hover || self.scopes.is_none() || !self.gutter {
            return;
        }
        // Always shown, or never (S23): nothing fades.
        if self.visuals.fold_arrows != FoldArrows::Hover {
            self.gutter_hover = over;
            return;
        }
        self.gutter_hover = over;
        // The markers fade in or out (D-242), repainting as they do.
        cx.request_animation();
        if over {
            let lines = self.visible_lines();
            for (a, _) in self.blocks_in(lines.clone()) {
                cx.set_needs_display_in(self.fold_rect(a));
            }
            // Doc comments' book icons (D-215).
            for (a, ..) in self.doc_blocks_in(lines) {
                let m = self.marker_rect(a);
                cx.set_needs_display_in(m);
            }
        } else {
            for r in std::mem::take(&mut self.fold_markers_drawn) {
                cx.set_needs_display_in(r);
            }
        }
    }

    /// Column Selection Mode: a ⇧-move grows the block of columns from
    /// where it started (D-213). False for any other action.
    fn column_move(&mut self, action: &Action) -> bool {
        use oxide_ui::kit::actions::*;
        let page = self.page_lines();
        let last = self.buffer.line_count().saturating_sub(1);
        let (anchor, head) = self.column_block.unwrap_or_else(|| {
            let (l, c) = self.buffer.char_to_line_col(self.buffer.caret());
            ((l, c), (l, c))
        });
        let (line, col) = head;
        let line_len = |l: usize| self.buffer.line_len(l);
        let head = if *action == MOVE_UP_SEL {
            (line.saturating_sub(1), col)
        } else if *action == MOVE_DOWN_SEL {
            ((line + 1).min(last), col)
        } else if *action == MOVE_LEFT_SEL {
            (line, col.saturating_sub(1))
        } else if *action == MOVE_RIGHT_SEL {
            (line, col + 1)
        } else if *action == MOVE_WORD_LEFT_SEL {
            (line, col.saturating_sub(4))
        } else if *action == MOVE_WORD_RIGHT_SEL {
            (line, col + 4)
        } else if *action == MOVE_TO_BEGINNING_OF_LINE_SEL {
            (line, 0)
        } else if *action == MOVE_TO_END_OF_LINE_SEL {
            (line, line_len(line))
        } else if *action == PAGE_UP_SEL {
            (line.saturating_sub(page), col)
        } else if *action == PAGE_DOWN_SEL {
            ((line + page).min(last), col)
        } else {
            return false;
        };
        self.buffer.column_select(anchor, head);
        self.column_block = Some((anchor, head));
        true
    }

    /// The fold commands (Code ▸ Folding). Returns whether one applied.
    fn fold_command(&mut self, action: &Action) -> bool {
        use oxide_ui::kit::actions::*;
        let caret_line = self.buffer.char_to_line_col(self.buffer.caret()).0;
        if let Some(done) = self.level_fold_command(action, caret_line) {
            return done;
        }
        if *action == EXPAND_REGION {
            // The fold on the caret's line, else one the caret's block holds.
            return self.expand(caret_line);
        }
        if *action == COLLAPSE_REGION {
            let Some(scopes) = self.scopes.clone() else {
                return false;
            };
            let chain = scopes.scopes_at(&self.buffer.rope(), caret_line);
            let folded: Vec<usize> = self.collapsed().iter().map(|f| f.1).collect();
            // What can fold around the caret: the blocks it's in (from
            // their bodies; also on a signature's lines), and comment runs
            // or imports holding it (D-214).
            let lo = chain
                .first()
                .map_or(caret_line, |c| c.0)
                .min(caret_line.saturating_sub(500));
            let blocks = self.blocks_in(lo..caret_line + 1);
            let mut candidates: Vec<(usize, usize)> = blocks
                .iter()
                .copied()
                .filter(|&(a, b)| a <= caret_line && caret_line <= b)
                .collect();
            for &(a, b) in &chain {
                if let Some(&f) = blocks.iter().find(|f| f.1 == b && f.0 >= a) {
                    candidates.push(f);
                }
            }
            candidates.sort_by_key(|&(a, b)| b - a);
            let Some(&(first, last)) = candidates.iter().find(|(a, _)| !folded.contains(a)) else {
                return false;
            };
            self.collapse(first, last);
            // The caret leaves the hidden lines for the fold's first line.
            if caret_line > first {
                let end = self
                    .buffer
                    .line_col_to_char(first, self.buffer.line_len(first));
                self.buffer.set_caret(end, false);
            }
            return true;
        }
        // Fold Selection (D-590): the selected lines, under the first.
        if *action == COLLAPSE_SELECTION {
            let r = self.buffer.sel.range();
            let (first, last) = (
                self.buffer.char_to_line_col(r.start).0,
                self.buffer.char_to_line_col(r.end).0,
            );
            if last <= first {
                return false;
            }
            self.collapse(first, last);
            let end = self
                .buffer
                .line_col_to_char(first, self.buffer.line_len(first));
            self.buffer.set_caret(end, false);
            return true;
        }
        if *action == TOGGLE_RENDERED_DOC {
            return self.toggle_rendered_doc();
        }
        if *action == TOGGLE_ALL_RENDERED_DOCS {
            return self.toggle_all_rendered_docs();
        }
        if *action == EXPAND_ALL_REGIONS {
            if self.folds.is_empty() {
                return false;
            }
            self.expand_all();
            return true;
        }
        if *action == COLLAPSE_ALL_REGIONS {
            let n = self.buffer.line_count();
            let blocks = self.blocks_in(0..n);
            if blocks.is_empty() {
                return false;
            }
            for (a, b) in blocks {
                self.collapse(a, b);
            }
            self.open_folds_at_carets();
            return true;
        }
        false
    }

    /// Every fold region with its depth (0: inside no other), for the
    /// recursive and level commands (S19).
    fn regions_with_depth(&self) -> Vec<(usize, usize, usize)> {
        let n = self.buffer.line_count();
        let mut blocks = self.blocks_in(0..n);
        blocks.sort_by_key(|&(a, b)| (a, std::cmp::Reverse(b)));
        blocks.dedup();
        let mut out = Vec::with_capacity(blocks.len());
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for (a, b) in blocks {
            while stack.last().is_some_and(|&(_, e)| e < a) {
                stack.pop();
            }
            let depth = stack.iter().filter(|&&(s, e)| s <= a && b <= e).count();
            out.push((a, b, depth));
            stack.push((a, b));
        }
        out
    }

    /// The region the caret's in for the recursive and level commands: a
    /// fold starting on its line, else the innermost block holding it.
    fn region_at(
        &self,
        regions: &[(usize, usize, usize)],
        line: usize,
    ) -> Option<(usize, usize, usize)> {
        regions
            .iter()
            .find(|r| r.0 == line)
            .or_else(|| {
                regions
                    .iter()
                    .filter(|r| r.0 <= line && line <= r.1)
                    .max_by_key(|r| r.2)
            })
            .copied()
    }

    /// The caret moved out of what's collapsed: to the end of the first
    /// line of the outermost fold hiding it.
    fn caret_out_of_folds(&mut self) {
        let line = self.buffer.char_to_line_col(self.buffer.caret()).0;
        if let Some(&(_, first, _)) = self
            .collapsed()
            .iter()
            .filter(|&&(_, a, b)| a < line && line <= b)
            .min_by_key(|f| f.1)
        {
            let end = self
                .buffer
                .line_col_to_char(first, self.buffer.line_len(first));
            self.buffer.set_caret(end, false);
        }
    }

    /// Expand or Collapse Recursively, the doc comments, and Expand (All)
    /// to Level N (IntelliJ's, S19). `None`: not one of them.
    fn level_fold_command(&mut self, action: &Action, caret_line: usize) -> Option<bool> {
        use oxide_ui::kit::actions::*;
        let all_level = EXPAND_ALL_TO_LEVEL.iter().position(|a| a == action);
        let level = EXPAND_TO_LEVEL.iter().position(|a| a == action);
        let doc = *action == EXPAND_DOC_COMMENTS || *action == COLLAPSE_DOC_COMMENTS;
        if !doc
            && all_level.is_none()
            && level.is_none()
            && *action != EXPAND_RECURSIVELY
            && *action != COLLAPSE_RECURSIVELY
        {
            return None;
        }
        if doc {
            let n = self.buffer.line_count();
            let blocks = self.doc_blocks_in(0..n);
            let before = self.fold_generation;
            for (a, b, _) in blocks {
                if *action == COLLAPSE_DOC_COMMENTS {
                    if b > a {
                        self.collapse(a, b);
                    }
                } else {
                    self.expand(a);
                }
            }
            self.caret_out_of_folds();
            return Some(self.fold_generation != before);
        }
        let regions = self.regions_with_depth();
        let before = self.fold_generation;
        // Collapse what's `level` or more below `under`'s depth (None:
        // the whole text), expanding what's above it.
        let apply = |this: &mut Self, within: Option<(usize, usize, usize)>, level: usize| {
            let (lo, hi, base) = within.unwrap_or((0, usize::MAX, 0));
            let inner: Vec<(usize, usize, usize)> = regions
                .iter()
                .copied()
                .filter(|r| r.0 >= lo && r.1 <= hi)
                .collect();
            for &(a, _, _) in &inner {
                this.expand(a);
            }
            for &(a, b, d) in &inner {
                if d - base >= level {
                    this.collapse(a, b);
                }
            }
        };
        if let Some(k) = all_level {
            apply(self, None, k + 1);
        } else if let Some(k) = level {
            let Some(r) = self.region_at(&regions, caret_line) else {
                return Some(false);
            };
            apply(self, Some(r), k + 1);
        } else {
            let Some(r) = self.region_at(&regions, caret_line) else {
                return Some(false);
            };
            if *action == EXPAND_RECURSIVELY {
                for &(a, b, _) in &regions {
                    if a >= r.0 && b <= r.1 {
                        self.expand(a);
                    }
                }
            } else {
                for &(a, b, _) in regions.iter().rev() {
                    if a >= r.0 && b <= r.1 {
                        self.collapse(a, b);
                    }
                }
            }
        }
        self.caret_out_of_folds();
        Some(self.fold_generation != before)
    }

    /// S19's editing and caret commands. `None`: not one of them.
    fn sweep_command(&mut self, action: &Action) -> Option<bool> {
        use oxide_ui::kit::actions::*;
        let version = self.buffer.version();
        let caret = self.buffer.selections();
        if *action == TRANSPOSE {
            self.buffer.transpose();
        } else if *action == SORT_LINES || *action == REVERSE_LINES {
            self.buffer.order_lines(*action == REVERSE_LINES);
        } else if *action == AUTO_INDENT_LINES {
            self.buffer.auto_indent_lines();
        } else if *action == FIND_WORD_AT_CARET {
            let found = self.buffer.find_word_at_caret();
            if found {
                self.reveal_caret();
            }
            return Some(found);
        } else if *action == FIND_NEXT && self.buffer.has_extra_carets() {
            // After Add Next Occurrence: skip this one (IntelliJ's F3).
            let skipped = self.buffer.skip_occurrence();
            if skipped {
                self.reveal_caret();
            }
            return Some(skipped);
        } else if [
            NEXT_PARAGRAPH,
            PREVIOUS_PARAGRAPH,
            NEXT_PARAGRAPH_SEL,
            PREVIOUS_PARAGRAPH_SEL,
        ]
        .contains(action)
        {
            self.buffer.paragraph_move(
                *action == NEXT_PARAGRAPH || *action == NEXT_PARAGRAPH_SEL,
                *action == NEXT_PARAGRAPH_SEL || *action == PREVIOUS_PARAGRAPH_SEL,
            );
            self.reveal_caret();
            return Some(true);
        } else if *action == SCROLL_TO_CENTER {
            self.center_caret();
            return Some(true);
        } else if [
            CARET_TO_PAGE_TOP,
            CARET_TO_PAGE_BOTTOM,
            CARET_TO_PAGE_TOP_SEL,
            CARET_TO_PAGE_BOTTOM_SEL,
        ]
        .contains(action)
        {
            let top = *action == CARET_TO_PAGE_TOP || *action == CARET_TO_PAGE_TOP_SEL;
            let extend = *action == CARET_TO_PAGE_TOP_SEL || *action == CARET_TO_PAGE_BOTTOM_SEL;
            let row = if top {
                (self.scroll_y / self.line_h).ceil()
            } else {
                ((self.scroll_y + self.bounds.h) / self.line_h).floor() - 1.0
            }
            .max(0.0) as usize;
            let row = row.min(self.row_count().saturating_sub(1));
            let line = self.line_of_row(row);
            let col = self.buffer.char_to_line_col(self.buffer.caret()).1;
            let at = self
                .buffer
                .line_col_to_char(line, col.min(self.buffer.line_len(line)));
            self.buffer.set_caret(at, extend);
            return Some(true);
        } else {
            return None;
        }
        let changed = self.buffer.version() != version || self.buffer.selections() != caret;
        if changed {
            self.reveal_caret();
        }
        Some(changed)
    }

    /// The row `line` shows on (a folded line: its fold's first line's).
    pub fn row_of(&self, line: usize) -> usize {
        self.folded().row(line)
    }

    /// The line shown on `row`.
    pub fn line_of_row(&self, row: usize) -> usize {
        self.folded().line(row)
    }

    /// Rows the text takes.
    pub fn row_count(&self) -> usize {
        self.folded().rows(self.buffer.line_count())
    }

    /// The styles changed somewhere (a parse or other analysis landed):
    /// pull them again for the visible rows and return the rects of rows
    /// whose styles differ from what's on screen. Precise where the
    /// source's own idea of "changed rows" may miss some (D-083).
    pub fn restyle(&mut self) -> Vec<Rect> {
        let Some(styles) = self.styles.clone() else {
            return Vec::new();
        };
        let rows = self.visible_lines();
        let fresh = styles.line_styles(&self.buffer.rope(), rows.clone());
        let fresh = self.with_highlighter(fresh, rows.start);
        // After new styles, rows on screen were drawn with the old ones.
        let all = std::mem::take(&mut self.restyle_all);
        let mut rects = Vec::new();
        for (row, spans) in rows.zip(fresh) {
            if all || self.line_spans.get(&row) != Some(&spans) {
                if all || self.line_spans.contains_key(&row) {
                    rects.push(self.row_rect(row));
                }
                self.line_spans.insert(row, spans);
            }
        }
        rects
    }

    /// [`restyle`](Self::restyle), only if the colours may have changed
    /// under rows already drawn: the text, or the styles' generation (a
    /// parse adopted, new semantic tokens; D-299). Not for scrolling: rows
    /// coming into view are styled as they're drawn. Cheap to call every
    /// frame (a view sharing a document, a diff's pane); `restyle` itself
    /// queries the syntax layer for every visible row (3 ms a frame on a
    /// 5,800-line file).
    pub fn restyle_if_changed(&mut self) -> Vec<Rect> {
        let Some(styles) = &self.styles else {
            return Vec::new();
        };
        let key = (self.buffer.version(), styles.generation());
        if !self.restyle_all && self.restyled_for.as_ref() == Some(&key) {
            return Vec::new();
        }
        self.restyled_for = Some(key);
        self.restyle()
    }

    /// Line numbers and the gutter, or not (a diff's left pane, whose
    /// numbers the divider draws beside it, D-300).
    pub fn set_gutter(&mut self, on: bool) {
        self.gutter = on;
    }

    /// Show the scrollbar's track at the right, or not (D-300).
    pub fn set_track(&mut self, on: bool) {
        self.track = on;
    }

    /// Draw line backgrounds through the gutter too (D-300).
    pub fn set_line_backgrounds_in_gutter(&mut self, on: bool) {
        self.line_bgs_in_gutter = on;
    }

    /// Send vertical wheel and trackpad scrolling to `sink` (px, added up)
    /// rather than scrolling this view (D-300); `None` to scroll itself.
    pub fn set_scroll_sink(&mut self, sink: Option<std::rc::Rc<std::cell::Cell<f32>>>) {
        self.scroll_sink = sink;
    }

    /// The scrollbar track's width: none when it's off.
    fn track_w(&self) -> f32 {
        if self.track { TRACK } else { 0.0 }
    }

    /// Take row styles from `styles` (the syntax layer) from now on.
    /// Rows' styles with the plain ones filled by the editor's own
    /// highlighter (S25: a language highlighted without a grammar; empty
    /// for others). `from` is the first row's line.
    fn with_highlighter(
        &self,
        mut rows: Vec<Vec<(Range<usize>, SpanStyle)>>,
        from: usize,
    ) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
        for (k, spans) in rows.iter_mut().enumerate() {
            if spans.is_empty() && from + k < self.buffer.line_count() {
                *spans = (self.highlight)(&self.buffer.line(from + k))
                    .into_iter()
                    .map(|(r, c)| (r, SpanStyle::from(c)))
                    .collect();
            }
        }
        rows
    }

    pub fn set_line_styles(&mut self, styles: std::rc::Rc<dyn LineStyles>) {
        self.styles = Some(styles);
        self.line_spans.clear();
        self.restyle_all = true;
    }

    /// Take block scopes from `scopes` (the syntax layer) for sticky
    /// headers (D-141).
    pub fn set_scopes(&mut self, scopes: std::rc::Rc<dyn Scopes>) {
        self.scopes = Some(scopes);
    }

    /// The sticky headers for the current scroll (D-141): each block whose
    /// first line has scrolled above its slot keeps that line pinned at the
    /// top, one slot per level, outermost first. Each is pushed up by its
    /// block's last line, so it leaves with the block. (line, top relative
    /// to the view.)
    fn sticky(&self) -> Vec<(usize, f32)> {
        let Some(scopes) = &self.scopes else {
            return Vec::new();
        };
        let rope = self.buffer.rope();
        let n = self.buffer.line_count();
        let mut stack: Vec<(usize, usize)> = Vec::new();
        while stack.len() < self.sticky_max {
            let d = stack.len();
            let slot = self.scroll_y + d as f32 * self.line_h;
            // The line under the headers so far.
            let probe_row = (slot / self.line_h) as usize;
            if probe_row >= self.row_count() {
                break;
            }
            let probe = self.line_of_row(probe_row);
            if probe >= n {
                break;
            }
            let chain = scopes.scopes_at(&rope, probe);
            if chain.len() <= d || chain[..d] != stack[..] {
                break;
            }
            let (start, end) = chain[d];
            // Its first line must be above the slot (else it's in view).
            if self.row_of(start) as f32 * self.line_h >= slot {
                break;
            }
            stack.push((start, end));
        }
        stack
            .iter()
            .enumerate()
            .map(|(i, &(start, end))| {
                let pushed = self.row_of(end) as f32 * self.line_h - self.scroll_y - self.line_h;
                (start, (i as f32 * self.line_h).min(pushed))
            })
            .filter(|&(_, y)| y > -self.line_h)
            .collect()
    }

    /// Set the gutter icons (line, icon), e.g. run markers (D-142); a
    /// line may have several, left to right in the order given (D-493).
    /// Returns the rows to repaint (those whose icons changed), or the
    /// whole view if the icon column changed width.
    pub fn set_gutter_markers(&mut self, markers: Vec<(usize, oxide_render::Icon)>) -> Vec<Rect> {
        if markers == self.markers {
            return Vec::new();
        }
        let mut per_line: HashMap<usize, usize> = HashMap::new();
        for (l, _) in &markers {
            *per_line.entry(*l).or_default() += 1;
        }
        let most = per_line.values().copied().max().unwrap_or(1).max(1);
        let icons_w = (most - 1) as f32 * ICON_STEP;
        if icons_w != self.icons_w {
            self.icons_w = icons_w;
            self.markers = markers;
            return vec![self.bounds];
        }
        let mut lines: Vec<usize> = self
            .markers
            .iter()
            .chain(&markers)
            .map(|(l, _)| *l)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        self.markers = markers;
        lines
            .into_iter()
            .map(|l| self.row_rect(l))
            .filter(|r| r.h > 0.0)
            .collect()
    }

    /// Tooltips for gutter icons, by (line, icon on the line) (D-482,
    /// D-493): shown when the mouse rests on the icon.
    pub fn set_gutter_marker_tips(&mut self, tips: Vec<((usize, usize), String)>) {
        self.marker_tips = tips;
    }

    /// Lines' coverage (S14): a bar each in the gutter, left of the change
    /// column, as IntelliJ's; its hits as its tooltip. Returns what to
    /// repaint.
    pub fn set_coverage(&mut self, lines: HashMap<usize, (Coverage, u64)>) -> Vec<Rect> {
        if lines == self.coverage {
            return Vec::new();
        }
        let mut rows: Vec<usize> = self.coverage.keys().chain(lines.keys()).copied().collect();
        rows.sort_unstable();
        rows.dedup();
        self.coverage = lines;
        // Their column, from the first row to the last.
        match (rows.first(), rows.last()) {
            (Some(&a), Some(&b)) => {
                let x = self.coverage_x();
                let top = self.bounds.y + self.row_of(a) as f32 * self.line_h - self.scroll_y;
                let bottom =
                    self.bounds.y + (self.row_of(b) + 1) as f32 * self.line_h - self.scroll_y;
                vec![
                    Rect::new(x - 1.0, top, CHANGE_W + 2.0, bottom - top)
                        .intersect(&self.content_rect()),
                ]
            }
            _ => Vec::new(),
        }
    }

    /// The lines' coverage as set.
    pub fn coverage(&self) -> &HashMap<usize, (Coverage, u64)> {
        &self.coverage
    }

    /// The coverage bars' x: just left of the change column.
    /// Show (or clear) a variable's estimated lifetime (S23). Returns
    /// what to repaint: its column over the lines either covers.
    pub fn set_lifetime(&mut self, lifetime: Option<Lifetime>) -> Vec<Rect> {
        if lifetime == self.lifetime {
            return Vec::new();
        }
        let lines = |l: &Option<Lifetime>| l.as_ref().map(|l| (*l.used.start(), l.held_to));
        let spans: Vec<(usize, usize)> = [lines(&self.lifetime), lines(&lifetime)]
            .into_iter()
            .flatten()
            .collect();
        self.lifetime = lifetime;
        let x = self.coverage_x();
        spans
            .into_iter()
            .map(|(a, b)| {
                let top = self.bounds.y + self.row_of(a) as f32 * self.line_h - self.scroll_y;
                let bottom =
                    self.bounds.y + (self.row_of(b) + 1) as f32 * self.line_h - self.scroll_y;
                Rect::new(x - 1.0, top, CHANGE_W + 2.0, bottom - top)
                    .intersect(&self.content_rect())
            })
            .collect()
    }

    /// The lifetime shown, if any.
    pub fn lifetime(&self) -> Option<&Lifetime> {
        self.lifetime.as_ref()
    }

    fn coverage_x(&self) -> f32 {
        self.bounds.x + self.gutter_width() - self.fold_w() - 2.0 * CHANGE_W - 3.0
    }

    /// Lines changed against version control (D-152). Returns what to
    /// repaint: the change column on the rows either set covers.
    pub fn set_change_markers(&mut self, changes: Vec<ChangeMarker>) -> Vec<Rect> {
        if changes == self.changes {
            return Vec::new();
        }
        let rects = self
            .changes
            .iter()
            .chain(&changes)
            .map(|c| self.change_column(c))
            .filter(|r| r.h > 0.0)
            .collect();
        self.changes = changes;
        rects
    }

    /// Scroll to `y` (logical px; clamped, snapped to device pixels), for
    /// an owner keeping views level (a diff's panes). Repaint the editor
    /// after.
    pub fn set_scroll_y(&mut self, y: f32) {
        self.momentum.velocity = 0.0;
        self.scroll_y = self.snap(y.clamp(0.0, self.max_scroll_y()));
    }

    /// A diff's backgrounds (D-153): `lines` (an empty range draws a line
    /// above its start) and `chars` (char ranges, e.g. the words that
    /// changed). Repaint the editor after.
    pub fn set_backgrounds(
        &mut self,
        lines: Vec<(Range<usize>, Paint)>,
        chars: Vec<(Range<usize>, Paint)>,
    ) -> bool {
        if lines == self.line_bgs && chars == self.char_bgs {
            return false;
        }
        self.line_bgs = lines;
        self.char_bgs = chars;
        true
    }

    /// Highlight the uses of the symbol at the caret (D-586): char ranges,
    /// and whether each writes it. Returns the rows to repaint (where
    /// the old ones and the new ones are).
    pub fn set_usages(&mut self, mut usages: Vec<(Range<usize>, bool)>) -> Vec<Rect> {
        usages.sort_by_key(|(r, _)| (r.start, r.end));
        if usages == self.usages {
            return Vec::new();
        }
        let len = self.buffer.len_chars();
        let mut lines: Vec<usize> = self
            .usages
            .iter()
            .chain(&usages)
            .flat_map(|(r, _)| {
                let line = |c: usize| self.buffer.char_to_line_col(c.min(len)).0;
                line(r.start)..=line(r.end)
            })
            .collect();
        lines.sort_unstable();
        lines.dedup();
        self.usages = usages;
        lines.into_iter().map(|l| self.row_rect(l)).collect()
    }

    /// The uses highlighted (D-586).
    pub fn usages(&self) -> &[(Range<usize>, bool)] {
        &self.usages
    }

    /// The backgrounds set by [`set_backgrounds`](Self::set_backgrounds):
    /// lines, then chars.
    pub fn backgrounds(&self) -> (&[Background], &[Background]) {
        (&self.line_bgs, &self.char_bgs)
    }

    pub fn change_markers(&self) -> &[ChangeMarker] {
        &self.changes
    }

    /// The change markers clicked since the last call (indices).
    pub fn take_change_clicks(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.change_clicks)
    }

    /// A change's mark in the gutter (window px): a bar beside its lines,
    /// or a small mark between lines for a deletion.
    pub fn change_rect(&self, c: &ChangeMarker) -> Rect {
        let x = self.bounds.x + self.gutter_width() - self.fold_w() - CHANGE_W - 1.0;
        let row = self.row_of(c.lines.start);
        let y = self.bounds.y + row as f32 * self.line_h - self.scroll_y;
        if c.lines.is_empty() {
            Rect::new(x, y - 3.0, CHANGE_W + 1.0, 6.0)
        } else {
            let rows = (self.row_of(c.lines.end - 1) + 1).saturating_sub(row);
            Rect::new(x, y, CHANGE_W, rows as f32 * self.line_h)
        }
    }

    /// The change marker under `pos`, if any (a little wider than its bar,
    /// to be easy to hit).
    fn change_at(&self, pos: (f32, f32)) -> Option<usize> {
        self.changes.iter().position(|c| {
            let r = self.change_rect(c);
            contains(&Rect::new(r.x - 3.0, r.y, r.w + 4.0, r.h), pos)
        })
    }

    /// The change column where a change's mark is, to repaint (wide
    /// enough to cover a deletion's mark, kept inside the view).
    fn change_column(&self, c: &ChangeMarker) -> Rect {
        let r = self.change_rect(c);
        Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0).intersect(&self.content_rect())
    }

    /// Focus Gutter's keys (S21): `None` when it isn't the gutter's (the
    /// keyboard isn't in the gutter, or the key leaves it); else whether
    /// it was handled.
    fn gutter_command(&mut self, action: &Action) -> Option<bool> {
        use oxide_ui::kit::actions::*;
        let items: Vec<(usize, usize)> = self.placed_markers().map(|(l, i, _)| (l, i)).collect();
        if *action == FOCUS_GUTTER {
            let caret = self.buffer.char_to_line_col(self.buffer.caret()).0;
            self.gutter_focus = items
                .iter()
                .find(|(l, _)| *l >= caret)
                .or(items.first())
                .copied();
            if let Some((l, _)) = self.gutter_focus {
                self.reveal_line(l);
            } else {
                self.status = Some("No icons in the gutter".into());
            }
            return Some(true);
        }
        let at = self.gutter_focus?;
        if !items.contains(&at) {
            self.gutter_focus = None;
            return None;
        }
        let next = if *action == MOVE_DOWN {
            items.iter().find(|(l, _)| *l > at.0).copied()
        } else if *action == MOVE_UP {
            let line = items.iter().rev().find(|(l, _)| *l < at.0).map(|(l, _)| *l);
            line.map(|line| (line, 0))
        } else if *action == MOVE_RIGHT {
            items
                .iter()
                .find(|&&(l, i)| l == at.0 && i == at.1 + 1)
                .copied()
        } else if *action == MOVE_LEFT {
            at.1.checked_sub(1).map(|i| (at.0, i))
        } else if *action == INSERT_NEWLINE {
            self.marker_clicks.push(at);
            self.gutter_focus = None;
            return Some(true);
        } else if *action == CANCEL {
            self.gutter_focus = None;
            return Some(true);
        } else {
            // Anything else: back to the text, which handles it.
            self.gutter_focus = None;
            return None;
        };
        if let Some(n) = next {
            self.gutter_focus = Some(n);
            self.reveal_line(n.0);
        }
        Some(true)
    }

    /// What the gutter's focused icon says (its tooltip), for screen
    /// readers.
    fn gutter_focus_text(&self) -> Option<String> {
        let at = self.gutter_focus?;
        Some(self.marker_tips.iter().find(|(k, _)| *k == at).map_or_else(
            || format!("Gutter icon on line {}", at.0 + 1),
            |(_, t)| format!("{} (line {})", t, at.0 + 1),
        ))
    }

    /// The gutter icon the keyboard is on (S21), if any.
    pub fn gutter_focus(&self) -> Option<(usize, usize)> {
        self.gutter_focus
    }

    /// Scroll so `line` shows, as the caret's is revealed.
    fn reveal_line(&mut self, line: usize) {
        let top = self.row_of(line) as f32 * self.line_h;
        let margin = (self.line_h * 2.0)
            .min(((self.bounds.h - self.line_h) / 2.0).max(0.0))
            .floor();
        if top < self.scroll_y + margin {
            self.scroll_y = (top - margin).max(0.0);
        } else if top + self.line_h > self.scroll_y + self.bounds.h - margin {
            self.scroll_y = top + self.line_h - self.bounds.h + margin;
        }
        self.scroll_y = self.snap(self.scroll_y.clamp(0.0, self.max_scroll_y()));
    }

    /// The gutter icons clicked since the last call: (line, which icon on
    /// the line, from 0 at the left).
    pub fn take_marker_clicks(&mut self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.marker_clicks)
    }

    /// The gutter icon's rect on a line (window px): the space between the
    /// line number and the text; the first of the line's icons.
    pub fn marker_rect(&self, line: usize) -> Rect {
        self.marker_rect_at(line, 0)
    }

    /// The rect of a line's `i`th icon (D-493).
    pub fn marker_rect_at(&self, line: usize, i: usize) -> Rect {
        let y = self.bounds.y + self.row_of(line) as f32 * self.line_h - self.scroll_y;
        let x = self.bounds.x + self.gutter_width() - self.fold_w() - self.number_right()
            + 4.0
            + i as f32 * ICON_STEP;
        Rect::new(x, y + (self.line_h - 14.0) / 2.0, 14.0, 14.0)
    }

    /// Where line numbers end, from the gutter's right before the folds:
    /// the icon column, wider for lines with several icons.
    fn number_right(&self) -> f32 {
        NUMBER_RIGHT + self.icons_w
    }

    /// The icons with their place on their line: (line, index, icon).
    fn placed_markers(&self) -> impl Iterator<Item = (usize, usize, &oxide_render::Icon)> {
        let mut seen: HashMap<usize, usize> = HashMap::new();
        self.markers.iter().map(move |(l, icon)| {
            let n = seen.entry(*l).or_default();
            let i = *n;
            *n += 1;
            (*l, i, icon)
        })
    }

    /// The gutter icon under `pos`: (line, index).
    fn marker_at(&self, pos: (f32, f32)) -> Option<(usize, usize)> {
        self.placed_markers()
            .find(|(l, i, _)| contains(&self.marker_rect_at(*l, *i), pos))
            .map(|(l, i, _)| (l, i))
    }

    /// The lines shown as sticky headers now (D-141), outermost first.
    /// Where the caret was last drawn (window px), for a popup opened
    /// from the keyboard (S19).
    pub fn caret_window_rect(&self) -> Option<Rect> {
        (self.caret_rect.w > 0.0 || self.caret_rect.h > 0.0).then_some(self.caret_rect)
    }

    /// Context Info's lines (S19): the first lines of the blocks around
    /// the caret that are scrolled out of view above, outermost first.
    pub fn context_lines(&self) -> Vec<usize> {
        let Some(scopes) = &self.scopes else {
            return Vec::new();
        };
        let line = self.buffer.char_to_line_col(self.buffer.caret()).0;
        scopes
            .scopes_at(&self.buffer.rope(), line)
            .into_iter()
            .map(|(first, _)| first)
            .filter(|&first| (self.row_of(first) as f32) * self.line_h < self.scroll_y)
            .collect()
    }

    pub fn sticky_lines(&self) -> Vec<usize> {
        self.sticky().into_iter().map(|(l, _)| l).collect()
    }

    /// The area sticky headers cover (with the shadow), as a window rect.
    fn sticky_area(&self, headers: &[(usize, f32)]) -> Option<Rect> {
        let bottom = headers
            .iter()
            .map(|&(_, y)| y + self.line_h)
            .fold(0.0f32, f32::max);
        (bottom > 0.0).then(|| {
            let c = self.content_rect();
            Rect::new(c.x, c.y, c.w, (bottom + STICKY_SHADOW).min(c.h))
        })
    }

    /// The window rect covering `rows` (clipped to the view), e.g. to
    /// repaint rows whose colours changed.
    pub fn rows_rect(&self, rows: Range<usize>) -> Rect {
        if rows.is_empty() {
            return Rect::default();
        }
        let a = self.row_rect(rows.start);
        let b = self.row_rect(rows.end - 1);
        let y0 = a.y.min(b.y);
        let y1 = (a.y + a.h).max(b.y + b.h);
        Rect::new(a.x, y0, a.w.max(b.w), (y1 - y0).max(0.0))
    }

    pub fn new(text: &str, path: Option<PathBuf>, highlight: Highlighter) -> Self {
        Self {
            buffer: Buffer::new(text),
            path,
            diagnostics: Vec::new(),
            all_diagnostics: Vec::new(),
            server_diagnostics: Vec::new(),
            extra_diagnostics: Vec::new(),
            problem_level: ProblemLevel::All,
            stripe_hover: None,
            stripe_tip: None,
            lens: None,
            floating: None,
            floating_hover: false,
            floating_pressed: false,
            floating_look: GlassLook::default(),
            highlight,
            line_spans: HashMap::new(),
            restyle_all: false,
            styles: None,
            minimap: false,
            mini_runs: HashMap::new(),
            mini_generation: 0,
            mini_hashes: (u64::MAX, HashMap::new()),
            mini_grab: None,
            mini_hover: false,
            scopes: None,
            hover_delay: Some(HOVER_DELAY),
            markers: Vec::new(),
            marker_clicks: Vec::new(),
            icons_w: 0.0,
            context_menu: None,
            sticky_menu: None,
            level_menu: None,
            changes: Vec::new(),
            coverage: HashMap::new(),
            lifetime: None,
            change_clicks: Vec::new(),
            line_bgs: Vec::new(),
            char_bgs: Vec::new(),
            usages: Vec::new(),
            gutter: true,
            visuals: Visuals::default(),
            strip_on_save: None,
            final_newline: None,
            margin_override: None,
            owner_saves: false,
            separators: Vec::new(),
            font_zoom: None,
            placeholder: None,
            annotations: None,
            sticky_max: MAX_STICKY,
            caret_blink: true,
            column_anchor: None,
            column_mode: false,
            column_block: None,
            folds: Vec::new(),
            line_hints: Vec::new(),
            hint_generation: 0,
            hint_spans: Default::default(),
            hint_hover: None,
            hint_clicks: Vec::new(),
            table_finder: None,
            table_options: table::TableOptions::default(),
            table_cache: Default::default(),
            table_hover: None,
            table_clicks: Vec::new(),
            wrapped_tables: Default::default(),
            fold_generation: 0,
            fold_labels: HashMap::new(),
            stripe_marks: Vec::new(),
            line_labels: None,
            restyled_for: None,
            track: true,
            line_bgs_in_gutter: false,
            scroll_sink: None,
            fold_ranges: Vec::new(),
            defaults_folded: false,
            regions: Default::default(),
            pending_folds: Vec::new(),
            pending_tries: 0,
            soft_wrap: false,
            wrap: None,
            wrap_generation: 0,
            rendered: Vec::new(),
            doc_renders: Default::default(),
            doc_styler: None,
            doc_link_clicks: Vec::new(),
            doc_link_boxes: Vec::new(),
            gutter_hover: false,
            fold_markers_drawn: Vec::new(),
            folded_cache: std::cell::RefCell::new((
                (u64::MAX, 0, 0),
                oxide_text::Folded::default(),
            )),
            line_h: LINE_HEIGHT,
            breakpoints: Vec::new(),
            bookmarks: Vec::new(),
            comments: CommentTokens::default(),
            pending_selection: None,
            submit_on_enter: false,
            submitted: false,
            on_paste: None,
            paste_transform: None,
            pending_swap: None,
            gutter_clicks: Vec::new(),
            marker_tips: Vec::new(),
            gutter_focus: None,
            read_only: false,
            scroll_past_end: true,
            bars: Scrollbars::new(true, false),
            clicks: Vec::new(),
            drag_moved: false,
            alt_press: None,
            alt_clicks: Vec::new(),
            execution_line: None,
            exec_drag: None,
            exec_moves: Vec::new(),
            bp_drag: None,
            bp_moves: Vec::new(),
            text_drag: None,
            text_drops: Vec::new(),
            add_drag: None,
            debug_values: Vec::new(),
            debug_parts: Vec::new(),
            value_clicks: Vec::new(),
            related: Vec::new(),
            pasted: Vec::new(),
            pasted_text: Vec::new(),
            annotation_w: 0.0,
            annotation_full: 0.0,
            annotation_chars: 0,
            number_cw: 0.0,
            annotation_from: 0.0,
            annotation_p: 1.0,
            annotation_open: false,
            annotation_clicks: Vec::new(),
            annotation_keys: Vec::new(),
            annotation_ages: Vec::new(),
            annotation_hover: None,
            annotation_menus: Vec::new(),
            sticky_drawn: Vec::new(),
            center_caret: false,
            caret_blame: None,
            caret_blame_span: None,
            caret_blame_hover: None,
            link: None,
            link_candidate: None,
            snippet: None,
            wants_completion: false,
            wants_choices: Vec::new(),
            space_expansion: false,
            hover_word: None,
            hover_asked: None,
            inlays: Vec::new(),
            extra_inlays: Vec::new(),
            inlay_index: Default::default(),
            inlay_extra: 0,
            search: Vec::new(),
            style: TextStyle {
                family: theme::MONO_FONT.into(),
                size: FONT_SIZE,
                line_height: LINE_HEIGHT / FONT_SIZE,
                cell_grid: true,
                weight: 400.0,
                ligatures: true,
            },
            scroll_y: 0.0,
            scroll_x: 0.0,
            momentum: Momentum { velocity: 0.0 },
            wheel_rest: Default::default(),
            lines: HashMap::new(),
            numbers: HashMap::new(),
            number_hover: None,
            dot_fades: Vec::new(),
            fold_shown: 0.0,
            cache_scale: 0.0,
            char_w: 7.8,
            preedit: None,
            bounds: Rect::default(),
            clipboard: arboard::Clipboard::new().ok(),
            caret_rect: Rect::default(),
            status: None,
            blink_epoch: Instant::now(),
            mouse: None,
            diag_hitboxes: Vec::new(),
            hover: None,
            tooltip_rect: None,
            problem_shown: None,
            arriving: Vec::new(),
            arriving_due: None,
            dragging: false,
            thumb_grab: None,
        }
    }

    /// The identifier being typed: `(start char index, text)` of the word
    /// ending at the caret, if any (and nothing is selected).
    pub fn word_before_caret(&self) -> Option<(usize, String)> {
        if !self.buffer.sel.is_empty() {
            return None;
        }
        let caret = self.buffer.caret();
        let (line, col) = self.buffer.char_to_line_col(caret);
        let chars: Vec<char> = self.buffer.line(line).chars().take(col).collect();
        let start = chars
            .iter()
            .rposition(|c| !(c.is_alphanumeric() || *c == '_'))
            .map_or(0, |i| i + 1);
        let word: String = chars[start..].iter().collect();
        let first = word.chars().next()?;
        (!first.is_ascii_digit()).then(|| (caret - (chars.len() - start), word))
    }

    /// Another view of the same text (a split, D-106): the same document,
    /// its own caret, scroll and hints. The workbench syncs it with
    /// `sync_shared`.
    /// `highlight` colours it until styles are set (as for `new`).
    pub fn share(&mut self, highlight: Highlighter) -> Self {
        let mut view = Self::new("", self.path.clone(), highlight);
        view.buffer = self.buffer.share();
        view.styles = self.styles.clone();
        view.scopes = self.scopes.clone();
        view.diagnostics = self.diagnostics.clone();
        view.comments = self.comments.clone();
        // Saving's settings (D-593).
        view.strip_on_save = self.strip_on_save;
        view.owner_saves = self.owner_saves;
        view.all_diagnostics = self.all_diagnostics.clone();
        view.server_diagnostics = self.server_diagnostics.clone();
        view.extra_diagnostics = self.extra_diagnostics.clone();
        view.problem_level = self.problem_level;
        view.visuals = self.visuals.clone();
        // The hints as they stand (fresh ones reach every view).
        let len = self.buffer.len_chars();
        let hints: Vec<Inlay> = self
            .inlays
            .iter()
            .filter_map(|(id, i)| {
                let m = self.buffer.marker(*id)?;
                let at = if i.before_next { m.start } else { m.end }.min(len);
                Some(Inlay { at, ..i.clone() })
            })
            .collect();
        view.set_inlays(hints);
        view
    }

    /// Catch up with edits made through another view of the same text
    /// (or saved there). Returns what to repaint: everything if anything
    /// changed (rows may have moved).
    pub fn sync_shared(&mut self) -> Vec<Rect> {
        self.buffer.catch_up();
        if self.buffer.take_dirty().is_some() {
            self.line_spans.clear();
            vec![self.bounds]
        } else {
            Vec::new()
        }
    }

    /// Highlight these matches (chars, sorted; empty to clear). Returns
    /// what to repaint.
    pub fn set_search(&mut self, matches: Vec<Range<usize>>) -> Vec<Rect> {
        if matches == self.search {
            return Vec::new();
        }
        self.search = matches;
        vec![self.bounds]
    }

    /// Whether the mouse is selecting text (a drag under way; D-675: the
    /// floating toolbar waits for it to finish).
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Select `all` (chars; the first the primary) and show the primary
    /// (D-675). Returns what to repaint.
    pub fn set_selections(&mut self, all: &[Selection]) -> Vec<Rect> {
        self.buffer.set_selections(all);
        self.reveal_caret();
        vec![self.bounds]
    }

    /// Select `range` (chars) and scroll it into view, as Find does with
    /// the current match. Returns what to repaint.
    pub fn select_range(&mut self, range: Range<usize>) -> Vec<Rect> {
        self.buffer.set_caret(range.start, false);
        self.buffer.set_caret(range.end, true);
        self.reveal_caret();
        vec![self.bounds]
    }

    /// Replace the inlay hints. Returns the rows to repaint (those whose
    /// hints changed).
    pub fn set_inlays(&mut self, inlays: Vec<Inlay>) -> Vec<Rect> {
        self.replace_inlays(false, inlays)
    }

    /// Replace the hints from elsewhere than the language server (D-720),
    /// shown with its. Returns the rows to repaint, as `set_inlays`.
    pub fn set_extra_inlays(&mut self, inlays: Vec<Inlay>) -> Vec<Rect> {
        let same = self.extra_inlays.len() == inlays.len()
            && self.extra_inlays.iter().zip(&inlays).all(|((m, a), b)| {
                a.label == b.label
                    && self
                        .buffer
                        .marker(*m)
                        .is_some_and(|r| r.start == b.at && r.end == b.at)
            });
        if same {
            return Vec::new();
        }
        self.replace_inlays(true, inlays)
    }

    /// The hints from elsewhere, where they are now (chars) and their
    /// labels.
    pub fn extra_inlays(&self) -> Vec<(usize, String)> {
        self.extra_inlays
            .iter()
            .filter_map(|(m, i)| Some((self.buffer.marker(*m)?.start, i.label.clone())))
            .collect()
    }

    /// Where the hints from elsewhere show now (chars: after text typed
    /// at their place).
    pub fn extra_inlays_end(&self) -> Vec<usize> {
        self.extra_inlays
            .iter()
            .filter_map(|(m, _)| Some(self.buffer.marker(*m)?.end))
            .collect()
    }

    fn replace_inlays(&mut self, extra: bool, inlays: Vec<Inlay>) -> Vec<Rect> {
        let before = self.inlays_by_line();
        let list = if extra {
            &mut self.extra_inlays
        } else {
            &mut self.inlays
        };
        for (id, _) in list.drain(..) {
            self.buffer.remove_marker(id);
        }
        let len = self.buffer.len_chars();
        for i in inlays {
            let at = i.at.min(len);
            let id = self.buffer.add_marker(at..at);
            let list = if extra {
                &mut self.extra_inlays
            } else {
                &mut self.inlays
            };
            list.push((id, i));
        }
        let after = self.inlays_by_line();
        self.inlay_index.replace(None);
        self.inlay_extra = after
            .values()
            .map(|v| v.iter().map(|i| i.text.chars().count()).sum::<usize>())
            .max()
            .unwrap_or(0);
        let mut lines: Vec<usize> = before
            .iter()
            .filter(|(l, v)| after.get(l) != Some(v))
            .map(|(l, _)| *l)
            .chain(
                after
                    .iter()
                    .filter(|(l, v)| before.get(l) != Some(v))
                    .map(|(l, _)| *l),
            )
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines.into_iter().map(|l| self.row_rect(l)).collect()
    }

    /// The hints, by line, as spliced in (where they are now).
    fn inlays_by_line(&self) -> InlaysByLine {
        let mut out: HashMap<usize, Vec<inlay::Insert>> = HashMap::new();
        let len = self.buffer.len_chars();
        for (id, i) in self.inlays.iter().chain(&self.extra_inlays) {
            let Some(m) = self.buffer.marker(*id) else {
                continue;
            };
            // Text typed at a hint's spot goes on the side it isn't on.
            let at = if i.before_next { m.start } else { m.end }.min(len);
            let (line, col) = self.buffer.char_to_line_col(at);
            let byte = self.buffer.line_col_to_byte(line, col);
            out.entry(line).or_default().push(inlay::insert(byte, i));
        }
        out
    }

    /// `line` as drawn: with its hints spliced in.
    fn display(&self, line: usize) -> inlay::Display {
        let text = self.buffer.line(line);
        let tabs = text.contains('\t');
        // Special characters as chips (S23).
        let specials = self.visuals.special_chars
            && !text.is_ascii()
            && text.chars().any(|c| inlay::special_name(c).is_some());
        // A table row's spacers and marker (D-1092).
        let table: Vec<inlay::Insert> = self
            .tables()
            .and_then(|l| l.inserts.get(&line).cloned())
            .unwrap_or_default();
        if self.inlays.is_empty()
            && self.extra_inlays.is_empty()
            && table.is_empty()
            && !tabs
            && !specials
        {
            return inlay::Display::default();
        }
        let version = self.buffer.version();
        let mut index = self.inlay_index.borrow_mut();
        if index.as_ref().is_none_or(|(v, _)| *v != version) {
            *index = Some((version, self.inlays_by_line()));
        }
        let mut inserts: Vec<inlay::Insert> = index
            .as_ref()
            .and_then(|(_, by_line)| by_line.get(&line).cloned())
            .unwrap_or_default();
        drop(index);
        inserts.extend(table);
        if tabs || specials {
            // Tabs to the file's tab stops (D-150).
            let width = self.buffer.format().indent.width;
            return inlay::Display::build(&text, inserts, width, specials);
        }
        if inserts.is_empty() {
            return inlay::Display::default();
        }
        inlay::Display::new(&text, inserts)
    }

    /// The column the caret at `line`, `col` is drawn in: past the inlay
    /// hints before it (D-101).
    fn display_col(&self, line: usize, col: usize) -> usize {
        let d = self.display(line);
        if d.is_empty() {
            return col;
        }
        let b = d.caret_pos(self.buffer.line_col_to_byte(line, col));
        d.text[..b.min(d.text.len())].chars().count()
    }

    /// Window rect (logical px) of the character cell at char index `at`,
    /// from the current scroll position: for anchoring popups (completion
    /// anchors at the start of the word, so it doesn't move while typing).
    /// Uses the monospace cell width, which is exact for ASCII.
    pub fn char_rect(&self, at: usize) -> Rect {
        let (line, col_char) = self.buffer.char_to_line_col(at);
        let col = self.display_col(line, col_char);
        // Wrapped (D-217): on its row, from that row's start.
        let sub = self.wrap_sub(line, col_char);
        let (sub, x) = match self.wrap_segment(line, sub) {
            // The first row from the display line's start (D-1092).
            Some((start, _, indent, _)) => (
                sub,
                (indent + col).saturating_sub(if sub == 0 {
                    0
                } else {
                    self.display_col(line, start)
                }),
            ),
            None => (0, col),
        };
        let x = self.text_x() + x as f32 * self.char_w;
        let y = self.bounds.y + (self.row_of(line) + sub) as f32 * self.line_h - self.scroll_y;
        Rect::new(x, y, self.char_w, self.line_h)
    }

    /// Replace chars `range` with `text` (e.g. accept a completion), as one
    /// undo step. Returns the rects to repaint.
    pub fn replace_chars(&mut self, range: std::ops::Range<usize>, text: &str) -> Vec<Rect> {
        let before = (self.scroll_x, self.scroll_y);
        let (line, _) = self.buffer.char_to_line_col(range.start);
        self.buffer.set_caret(range.start, false);
        self.buffer.set_caret(range.end, true);
        self.buffer.paste(text);
        self.reveal_caret();
        if (self.scroll_x, self.scroll_y) != before {
            vec![self.bounds]
        } else {
            vec![self.row_rect(line)]
        }
    }

    /// Type spoken words over the selection (D-1798490788): `text` with the
    /// space before each word, the first's left out where the text before
    /// the caret needs none. Each word comes into focus after the one
    /// before it. Through `tree.get_mut`. False in a read-only editor.
    pub fn insert_spoken(&mut self, text: &str) -> bool {
        if self.read_only {
            return false;
        }
        self.buffer.catch_up();
        self.preedit = None;
        let over = self.buffer.sel.range();
        let (before, after) = {
            let rope = self.buffer.rope();
            let before = over.start.checked_sub(1).map(|i| rope.char(i));
            (before, rope.get_char(over.end))
        };
        let text = match before {
            Some(c) if !c.is_whitespace() && !matches!(c, '(' | '[' | '{') => text,
            _ => text.trim_start(),
        };
        if text.is_empty() {
            return true;
        }
        let now = Instant::now();
        // The words of before this, where they are: typing right after one
        // would grow its marker over the new ones.
        let ended = |a: &Arriving| now > a.begins + theme::motion::WORD * 2;
        let mut kept = Vec::new();
        for a in std::mem::take(&mut self.arriving) {
            let at = self.buffer.marker(a.marker);
            self.buffer.remove_marker(a.marker);
            if let Some(r) = at.filter(|r| r.end <= over.start && !ended(&a)) {
                kept.push((r, a.begins, a.sharp));
            }
        }
        let spaced = after.is_some_and(char::is_alphanumeric);
        self.buffer
            .insert(&format!("{text}{}", if spaced { " " } else { "" }));
        let mut end = self.buffer.caret();
        if spaced {
            end -= 1;
            self.buffer.set_caret(end, false);
        }
        if !theme::motion::instant() {
            let start = end - text.chars().count();
            let mut begins = kept
                .last()
                .map_or(now, |k| now.max(k.1 + theme::motion::WORD_STAGGER));
            let mut word: Option<usize> = None;
            for (i, c) in text.chars().chain([' ']).enumerate() {
                if !c.is_whitespace() {
                    word.get_or_insert(start + i);
                } else if let Some(from) = word.take() {
                    kept.push((from..start + i, begins, false));
                    begins += theme::motion::WORD_STAGGER;
                }
            }
        }
        for (range, begins, sharp) in kept {
            let marker = self.buffer.add_marker(range);
            self.arriving.push(Arriving {
                marker,
                begins,
                sharp,
            });
        }
        self.arriving_due = None;
        self.blink_epoch = now;
        self.reveal_caret();
        true
    }

    /// The words arriving within chars `on`: each one's chars, opacity and
    /// blur (sigma, logical px) at `now`.
    fn arriving_on(&self, on: Range<usize>, now: Instant) -> Vec<(Range<usize>, f32, f32)> {
        self.arriving
            .iter()
            .filter_map(|a| {
                let r = self.buffer.marker(a.marker)?;
                let r = r.start.max(on.start)..r.end.min(on.end);
                let t = now.saturating_duration_since(a.begins).as_secs_f32()
                    / theme::motion::WORD.as_secs_f32();
                let k = theme::motion::EASE_RESPOND.at(t);
                (r.start < r.end).then_some((r, k, (1.0 - k) * theme::motion::WORD_BLUR))
            })
            .collect()
    }

    /// Paint the rows with words arriving, over the others, and ask for
    /// the next frame while any still are.
    fn draw_arriving(&mut self, cx: &mut DrawCx, rows: Vec<ArrivingRow>, clip: Rect, now: Instant) {
        if self.arriving.is_empty() {
            return;
        }
        // How far a blur reaches past its word.
        let reach = (theme::motion::WORD_BLUR * 3.0).ceil();
        let mut areas = Vec::new();
        cx.scene.push_clip(clip);
        for row in &rows {
            let ArrivingRow {
                line,
                at,
                shown,
                words,
            } = row;
            cx.text.paint_line_focusing(cx.scene, line, *at, |x| {
                // A glyph's start, a hair in: positions are floats.
                let x = x + 0.5;
                if !shown.contains(&x) {
                    return (0.0, 0.0);
                }
                words
                    .iter()
                    .find(|w| w.0.contains(&x))
                    .map_or((1.0, 0.0), |w| (w.1, w.2))
            });
            areas.push(
                Rect::new(
                    self.bounds.x,
                    at.1 - reach,
                    self.bounds.w,
                    self.line_h + 2.0 * reach,
                )
                .intersect(&self.bounds),
            );
        }
        cx.scene.pop_clip();
        // Only a frame of its own ends a word: one that repaints something
        // else mustn't leave its blur behind.
        if self.arriving_due.is_some_and(|d| now < d) {
            return;
        }
        let mut arriving = std::mem::take(&mut self.arriving);
        arriving.retain_mut(|a| {
            let over = now >= a.begins + theme::motion::WORD;
            if over && a.sharp {
                self.buffer.remove_marker(a.marker);
                return false;
            }
            a.sharp = over;
            true
        });
        self.arriving = arriving;
        self.arriving_due = None;
        if !self.arriving.is_empty() && !areas.is_empty() {
            let due = now + theme::motion::FRAME;
            for area in areas {
                cx.set_needs_display_in_at(area, due);
            }
            self.arriving_due = Some(due);
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.is_modified()
    }

    pub fn diagnostics(&self) -> &[EditorDiagnostic] {
        &self.diagnostics
    }

    /// Replace the diagnostics. Returns the rects that need repainting:
    /// rows whose problems changed, plus the error stripe. Use with
    /// `WidgetTree::get_mut_quiet` and `invalidate`.
    pub fn set_diagnostics(&mut self, diagnostics: Vec<EditorDiagnostic>) -> Vec<Rect> {
        self.server_diagnostics = diagnostics;
        let all = self.merged_diagnostics();
        self.show_diagnostics(all)
    }

    /// The problems from elsewhere than the language server, as they are
    /// now (moved with edits).
    pub fn extra_diagnostics(&self) -> &[EditorDiagnostic] {
        &self.extra_diagnostics
    }

    /// Replace the problems from elsewhere than the language server
    /// (D-622: a failed test's line), shown with its. Returns the rects
    /// to repaint, as [`Self::set_diagnostics`].
    pub fn set_extra_diagnostics(&mut self, diagnostics: Vec<EditorDiagnostic>) -> Vec<Rect> {
        if diagnostics == self.extra_diagnostics {
            return Vec::new();
        }
        self.extra_diagnostics = diagnostics;
        let all = self.merged_diagnostics();
        self.show_diagnostics(all)
    }

    fn merged_diagnostics(&self) -> Vec<EditorDiagnostic> {
        let mut all = self.server_diagnostics.clone();
        all.extend(self.extra_diagnostics.iter().cloned());
        all
    }

    fn show_diagnostics(&mut self, diagnostics: Vec<EditorDiagnostic>) -> Vec<Rect> {
        fn by_line(ds: &[EditorDiagnostic]) -> HashMap<usize, Vec<(usize, usize, &str)>> {
            let mut m: HashMap<usize, Vec<(usize, usize, &str)>> = HashMap::new();
            for d in ds {
                m.entry(d.line)
                    .or_default()
                    .push((d.start, d.end, d.message.as_str()));
            }
            m
        }
        // What the level shows (D-590); the widget's counts may change.
        let widget = self.problems_widget();
        let floating = self.floating_rect().map(floating_drawn);
        let counts_before = self.problem_counts();
        self.all_diagnostics = diagnostics;
        let counts_changed = self.problem_counts() != counts_before;
        let diagnostics: Vec<EditorDiagnostic> = self
            .all_diagnostics
            .iter()
            .filter(|d| self.problem_level.shows(d))
            .cloned()
            .collect();
        let (old, new) = (by_line(&self.diagnostics), by_line(&diagnostics));
        let changed: HashSet<usize> = old
            .keys()
            .chain(new.keys())
            .copied()
            .filter(|l| old.get(l) != new.get(l))
            .collect();
        let mut rects: Vec<Rect> = changed.iter().map(|&l| self.row_rect(l)).collect();
        // A folded block with a changed line: its chip, red with an error
        // inside (S23).
        for f in self.collapsed() {
            if changed.iter().any(|&l| l > f.1 && l <= f.2) {
                rects.push(self.row_rect(f.1));
            }
        }
        // Only the error-stripe marks for those lines, not the whole track:
        // a full-height track rect would merge with every row rect.
        rects.extend(changed.iter().map(|&l| self.stripe_mark(l)));
        if !changed.is_empty() {
            if let Some(t) = self.tooltip_rect.take() {
                rects.push(t);
            }
            self.hover = None;
        }
        if self.diagnostics != diagnostics {
            self.problem_shown = None;
        }
        self.diagnostics = diagnostics;
        if counts_changed {
            rects.extend(widget);
            rects.extend(self.problems_widget());
            // The floating button moves with the widget.
            rects.extend(floating);
            rects.extend(self.floating_rect().map(floating_drawn));
        }
        if !changed.is_empty() {
            if let Some(t) = self.stripe_tip.take() {
                rects.push(t);
            }
            self.stripe_hover = None;
        }
        rects
    }

    /// Which problems show (D-590). Returns whether it changed (repaint
    /// the editor then).
    pub fn set_problem_level(&mut self, level: ProblemLevel) -> bool {
        if level == self.problem_level {
            return false;
        }
        self.problem_level = level;
        let all = std::mem::take(&mut self.all_diagnostics);
        self.diagnostics.clear();
        self.show_diagnostics(all);
        true
    }

    pub fn problem_level(&self) -> ProblemLevel {
        self.problem_level
    }

    /// The problems widget at the top right of the text (D-590): while
    /// the file has problems or shows fewer than all.
    fn problems_widget(&self) -> Option<Rect> {
        if !self.gutter
            || (self.all_diagnostics.is_empty() && self.problem_level == ProblemLevel::All)
        {
            return None;
        }
        let t = self.text_rect();
        let w = self.counts_w() + WIDGET_LEVEL + 2.0 * WIDGET_ARROW + 8.0;
        let r = Rect::new(t.x + t.w - w - 8.0, self.bounds.y + 4.0, w, WIDGET_H);
        (r.x > t.x).then_some(r)
    }

    /// How many problems of each severity the widget shows (IntelliJ's
    /// inspection widget, D-590): errors, warnings, weak warnings (grammar
    /// errors with them, as the Problems window has it), typos.
    fn problem_counts(&self) -> [usize; 4] {
        let mut n = [0; 4];
        for d in &self.all_diagnostics {
            let i = match d.look() {
                _ if d.error => 0,
                Look::Error | Look::Auto => 0,
                Look::Warning | Look::Custom { .. } => 1,
                Look::Weak | Look::Grammar => 2,
                Look::Typo => 3,
            };
            n[i] += 1;
        }
        n
    }

    /// The widget's counts' width: a slot for each severity it has, or one
    /// for the check it shows with none.
    fn counts_w(&self) -> f32 {
        let shown = self.problem_counts().iter().filter(|&&n| n > 0).count();
        WIDGET_COUNT * shown.max(1) as f32
    }

    /// The floating button's place (S22): under the problems widget, at
    /// the text's right.
    fn floating_rect(&self) -> Option<Rect> {
        self.floating.as_ref()?;
        if !self.gutter {
            return None;
        }
        let t = self.text_rect();
        let y = self.bounds.y + 4.0 + self.problems_widget().map_or(0.0, |w| w.h + 4.0);
        let r = Rect::new(t.x + t.w - FLOAT_SIZE - 8.0, y, FLOAT_SIZE, FLOAT_SIZE);
        (r.x > t.x).then_some(r)
    }

    /// Its tip, left of it while the mouse is on it (estimated generously
    /// from its length, to erase exactly).
    fn floating_tip_rect(&self) -> Option<Rect> {
        if !self.floating_hover {
            return None;
        }
        let r = self.floating_rect()?;
        let tip = &self.floating.as_ref()?.tip;
        let w = (tip.chars().count() as f32 * 7.5 + 20.0).min(r.x - self.text_rect().x - 4.0);
        (w > 0.0).then(|| Rect::new(r.x - w - 4.0, r.y + 1.0, w, FLOAT_SIZE - 2.0))
    }

    /// What's fixed over the text (D-590): the problems widget, a stripe
    /// mark's message, the floating button and its tip.
    fn fixed_rects(&self) -> Vec<Rect> {
        self.problems_widget()
            .into_iter()
            .chain(self.stripe_tip)
            .chain(self.lens.map(|l| l.1))
            .chain(self.floating_rect().map(floating_drawn))
            .chain(self.floating_tip_rect())
            .collect()
    }

    /// Show a floating button, or none (S22). Returns what to repaint.
    pub fn set_floating_button(&mut self, button: Option<FloatingButton>) -> Vec<Rect> {
        if self.floating == button {
            return Vec::new();
        }
        let mut rects: Vec<Rect> = self
            .floating_rect()
            .map(floating_drawn)
            .into_iter()
            .chain(self.floating_tip_rect())
            .collect();
        self.floating = button;
        self.floating_hover = false;
        self.floating_pressed = false;
        rects.extend(self.floating_rect().map(floating_drawn));
        rects
    }

    /// Where it's shown.
    pub fn floating_button_rect(&self) -> Option<Rect> {
        self.floating_rect()
    }

    pub fn floating_button(&self) -> Option<&FloatingButton> {
        self.floating.as_ref()
    }

    fn damage_floating(&self, cx: &mut EventCx) {
        if let Some(r) = self.floating_rect() {
            cx.set_needs_display_in(floating_drawn(r));
        }
    }

    /// It's glass, as `Button` is (D-1798335386).
    fn floating_glass(&self, r: Rect) -> oxide_render::Glass {
        self.floating_look.at(r, GLASS_RADIUS, false, true)
    }

    fn draw_floating(&mut self, cx: &mut DrawCx) {
        let (Some(r), Some(b)) = (self.floating_rect(), self.floating.clone()) else {
            return;
        };
        let s = cx.scale;
        if self
            .floating_look
            .follow(self.floating_hover, self.floating_pressed)
        {
            cx.set_needs_display_in_at(floating_drawn(r), Instant::now() + theme::motion::FRAME);
        }
        cx.scene.glass(self.floating_glass(r));
        let at = (
            ((r.x + (r.w - 16.0) / 2.0) * s).round() / s,
            ((r.y + (r.h - 16.0) / 2.0) * s).round() / s,
        );
        cx.text.paint_icon(cx.scene, &b.icon, at, 16.0, 1.0);
        if let Some(t) = self.floating_tip_rect() {
            let style = oxide_ui::kit::widgets::ui_style(12.0);
            let line = cx
                .text
                .shape_line(&b.tip, &[], theme::TEXT.get(), &style, s);
            cx.scene.quad(
                Quad::fill(t, theme::POPUP.get())
                    .rounded(5.0)
                    .border(1.0, theme::BORDER.get()),
            );
            cx.scene.push_clip(t);
            let y = ((t.y + (t.h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &line, (t.x + 8.0, y));
            cx.scene.pop_clip();
        }
    }

    /// Draw the problems widget (D-590): error and warning counts, the
    /// level, previous and next.
    fn draw_problems_widget(&mut self, cx: &mut DrawCx) {
        let Some(r) = self.problems_widget() else {
            return;
        };
        let s = cx.scale;
        cx.scene.push_layer();
        cx.scene.quad(
            Quad::fill(r, theme::POPUP.get())
                .rounded(5.0)
                .border(1.0, theme::BORDER.get()),
        );
        let style = oxide_ui::kit::widgets::ui_style(12.0);
        let mid = |h: f32| ((r.y + (r.h - h) / 2.0) * s).round() / s;
        let mut x = r.x + 6.0;
        let icons = [
            oxide_ui::icons::problem_error(),
            oxide_ui::icons::problem_warning(),
            oxide_ui::icons::problem_weak_warning(),
            oxide_ui::icons::problem_typo(),
        ];
        let counts = self.problem_counts();
        // Each severity it has, IntelliJ's: none, a check.
        if counts.iter().all(|&n| n == 0) {
            let icon = oxide_ui::icons::actions_checked();
            cx.text
                .paint_icon(cx.scene, icon, ((x * s).round() / s, mid(14.0)), 14.0, 1.0);
        }
        for (icon, n) in icons.into_iter().zip(counts).filter(|(_, n)| *n > 0) {
            cx.text
                .paint_icon(cx.scene, icon, ((x * s).round() / s, mid(14.0)), 14.0, 1.0);
            let t = cx
                .text
                .shape_line(&n.to_string(), &[], theme::TEXT.get(), &style, s);
            cx.text
                .paint_line(cx.scene, &t, (x + 17.0, mid(t.height / s)));
            x += WIDGET_COUNT;
        }
        let level = cx.text.shape_line(
            self.problem_level.label(),
            &[],
            theme::TEXT_MUTED.get(),
            &style,
            s,
        );
        cx.text.paint_line(
            cx.scene,
            &level,
            (r.x + 4.0 + self.counts_w(), mid(level.height / s)),
        );
        let ax = r.x + 4.0 + self.counts_w() + WIDGET_LEVEL;
        for (i, icon) in [
            oxide_ui::icons::chevron_up(),
            oxide_ui::icons::chevron_down(),
        ]
        .into_iter()
        .enumerate()
        {
            let at = (
                ((ax + i as f32 * WIDGET_ARROW + 2.0) * s).round() / s,
                mid(14.0),
            );
            cx.text.paint_icon(cx.scene, icon, at, 14.0, 1.0);
        }
    }

    /// What a click at `pos` in the widget does: 0 counts, 1 level,
    /// 2 previous, 3 next.
    fn widget_part(&self, pos: (f32, f32)) -> Option<usize> {
        let r = self.problems_widget()?;
        if !contains(&r, pos) {
            return None;
        }
        let x = pos.0 - r.x - 4.0;
        let counts = self.counts_w();
        let ends = [
            counts,
            counts + WIDGET_LEVEL,
            counts + WIDGET_LEVEL + WIDGET_ARROW,
        ];
        Some(ends.iter().position(|&e| x < e).unwrap_or(3))
    }

    /// The problem whose stripe mark is at `pos` (with a little slack).
    fn stripe_problem_at(&self, pos: (f32, f32)) -> Option<usize> {
        let track = self.track_rect();
        if pos.0 < track.x || pos.0 >= track.x + track.w {
            return None;
        }
        self.diagnostics.iter().position(|d| {
            let m = self.stripe_mark(d.line);
            pos.1 >= m.y - 2.0 && pos.1 < m.y + m.h + 2.0
        })
    }

    /// Where a stripe mark's message shows: left of the track, at the
    /// mark (estimated generously from its length, to erase exactly).
    fn stripe_tip_rect(&self, i: usize) -> Option<Rect> {
        let d = self.diagnostics.get(i)?;
        let m = self.stripe_mark(d.line);
        let track = self.track_rect();
        let w = (d.message.chars().count() as f32 * 7.5 + 24.0).min(track.x - self.bounds.x - 8.0);
        let y = (m.y - 10.0).clamp(self.bounds.y, self.bounds.y + self.bounds.h - 24.0);
        Some(Rect::new(track.x - w - 4.0, y, w, 24.0))
    }

    /// Put the caret on problem `i` and show its message there (a stripe
    /// mark clicked; D-590).
    fn go_to_problem_at(&mut self, i: usize) -> bool {
        let Some(&(at, _)) = self.problem_starts().iter().find(|(_, j)| *j == i) else {
            return false;
        };
        self.buffer.set_caret(at, false);
        self.center_caret = true;
        self.problem_shown = Some((i, at, self.buffer.version()));
        true
    }

    /// A plain text box (D-154): no gutter or minimap, `placeholder` shown
    /// while it's empty.
    /// Read-only (D-181): selecting, moving, scrolling and Copy work;
    /// typing and editing commands are declined, so they reach the owner
    /// (a console sends them to its program).
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Whether typing is refused (a preview of a file read from disk).
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Enter sends (`take_submit`) and ⇧Enter starts a line: a chat's
    /// composer (D-260).
    pub fn submit_on_enter(mut self) -> Self {
        self.submit_on_enter = true;
        self
    }

    /// Asked first on Paste: return true if it took the clipboard
    /// (attached files or an image), so the text isn't pasted (D-285).
    /// What pasting makes of the clipboard's text (D-804).
    pub fn set_paste_transform(&mut self, f: Option<PasteTransform>) {
        self.paste_transform = f;
    }

    pub fn on_paste(mut self, f: impl FnMut() -> bool + 'static) -> Self {
        self.on_paste = Some(Box::new(f));
        self
    }

    /// Whether Enter was pressed to send since the last call.
    pub fn take_submit(&mut self) -> bool {
        std::mem::take(&mut self.submitted)
    }

    /// Whether the caret's line is highlighted: in a document or a console,
    /// not in a box to type in (a commit message, a chat's composer; D-260),
    /// where it would look like a second background behind the text.
    fn highlights_line(&self) -> bool {
        self.placeholder.is_none() || self.read_only
    }

    /// No scrolling past the last line (a log's view, D-182).
    pub fn no_scroll_past_end(mut self) -> Self {
        self.scroll_past_end = false;
        self
    }

    /// Show a horizontal scrollbar when lines are wider than the view
    /// (the default; the Appearance setting can still hide it, D-187).
    pub fn horizontal_scrollbar(mut self, show: bool) -> Self {
        self.bars.show.0 = show;
        self
    }

    /// Plain clicks on the text since the last call: where the caret went.
    pub fn take_clicks(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.clicks)
    }

    /// What a read-only editor still does: move, select, scroll, copy.
    fn allowed_read_only(action: &Action) -> bool {
        let n = action.0.as_ref();
        n.starts_with("move")
            || n.starts_with("page")
            // Navigation (D-587).
            || matches!(
                n,
                "editor.matchBrace"
                    | "editor.codeBlockStart"
                    | "editor.codeBlockEnd"
                    | "editor.nextChange"
                    | "editor.previousChange"
                    | "editor.gotoNextError"
                    | "editor.gotoPreviousError"
            )
            || n.starts_with("scroll")
            // S19's: caret moves, finding and folding.
            || n.starts_with("editor.moveToPage")
            || n.starts_with("editor.forwardParagraph")
            || n.starts_with("editor.backwardParagraph")
            || n == "editor.findWordAtCaret"
            || n == "editor.scrollToCenter"
            || n.starts_with("editor.expand")
            || n.starts_with("editor.collapse")
            || n == "selectAll"
            || n == "copy"
            || n == "cancelOperation"
    }

    pub fn plain(mut self, placeholder: &str) -> Self {
        self.gutter = false;
        self.minimap = false;
        self.placeholder = Some(placeholder.to_string());
        self
    }

    pub fn placeholder(&self) -> Option<&str> {
        self.placeholder.as_deref()
    }

    /// Change a plain box's placeholder (an agent's prompt while it works:
    /// what's typed queues, D-322). Whether it changed (repaint then).
    pub fn set_placeholder(&mut self, placeholder: &str) -> bool {
        if self.placeholder.as_deref() == Some(placeholder) {
            return false;
        }
        self.placeholder = Some(placeholder.to_string());
        true
    }

    /// Blame annotations (D-156): a label per line, or `None` to hide the
    /// column. Returns whether anything changed: repaint the editor (the
    /// gutter's width changes), and `tree.start_animation` it, as the
    /// column slides open or closed (D-475). Hidden, the labels stay until
    /// it has closed.
    pub fn set_annotations(&mut self, annotations: Option<Vec<Option<String>>>) -> bool {
        let was_open = self.annotation_open;
        let at = self.annotation_openness();
        match annotations {
            Some(a) => {
                if self.annotation_open && self.annotations.as_ref() == Some(&a) {
                    return false;
                }
                // In the line numbers' size (D-475): measured in it.
                self.annotation_chars = a
                    .iter()
                    .flatten()
                    .map(|l| l.chars().count())
                    .max()
                    .unwrap_or(0);
                self.annotations = Some(a);
                self.annotation_open = true;
            }
            None => {
                if !self.annotation_open {
                    return false;
                }
                self.annotation_open = false;
            }
        }
        // A new move when the way it's going changed: from where it is.
        if self.annotation_open != was_open {
            self.annotation_from = at;
            self.annotation_p = 0.0;
        }
        if theme::motion::instant() {
            self.annotation_p = 1.0;
        }
        self.sync_annotation_w();
        true
    }

    /// How open the blame column is (0 to 1): this move's ease-out from
    /// where it began to where it's going.
    fn annotation_openness(&self) -> f32 {
        let target = if self.annotation_open { 1.0 } else { 0.0 };
        let e = theme::motion::EASE_REVEAL.at(self.annotation_p);
        self.annotation_from + (target - self.annotation_from) * e
    }

    /// The hints over lines (D-481): each line and its pieces (none yet:
    /// an empty row, kept for them), replacing any before. Lines not
    /// given have none. Returns what to repaint: everything when rows
    /// move, else only the changed hints' own rows, those in view (none
    /// for a count that lands out of sight: a frame drawn for it would
    /// show nothing new; D-1798680518).
    pub fn set_line_hints(&mut self, hints: Vec<(usize, Vec<HintPart>)>) -> Vec<Rect> {
        let now: Vec<Option<usize>> = self
            .line_hints
            .iter()
            .map(|(m, _)| self.hint_line(*m))
            .collect();
        if now.iter().copied().eq(hints.iter().map(|h| Some(h.0))) {
            let view = self.text_rect();
            let mut rects = Vec::new();
            for (i, (line, parts)) in hints.into_iter().enumerate() {
                if self.line_hints[i].1 == parts {
                    continue;
                }
                self.line_hints[i].1 = parts;
                // Where its pieces were drawn, for the mouse.
                self.hint_spans.borrow_mut().remove(&line);
                if self.hint_hover.is_some_and(|(l, _)| l == line) {
                    self.hint_hover = None;
                }
                let row = self.hint_row_rect(line).intersect(&view);
                if row.w > 0.0 && row.h > 0.0 {
                    rects.push(row);
                }
            }
            return rects;
        }
        for (m, _) in std::mem::take(&mut self.line_hints) {
            self.buffer.remove_marker(m);
        }
        let n = self.buffer.line_count();
        for (line, parts) in hints {
            // No pieces yet keeps the row (its counts on the way), so the
            // text doesn't jump when they come.
            if line >= n {
                continue;
            }
            let at = self.buffer.rope().line_to_char(line);
            let m = self.buffer.add_marker(at..at);
            self.line_hints.push((m, parts));
        }
        self.hint_generation += 1;
        self.hint_spans.borrow_mut().clear();
        self.hint_hover = None;
        vec![self.bounds]
    }

    /// Tables in the text (D-1092): the language's finder (none: no
    /// tables) and what's shown of them. Returns whether what's shown may
    /// have changed: repaint the editor then (rows move).
    pub fn set_tables(
        &mut self,
        finder: Option<table::TableFinder>,
        options: table::TableOptions,
    ) -> bool {
        let changed = finder.is_some() != self.table_finder.is_some()
            || (finder.is_some() && options != self.table_options);
        self.table_finder = finder;
        self.table_options = options;
        if changed {
            self.table_cache.replace(None);
            self.inlay_index.replace(None);
            self.hint_generation += 1;
            self.table_hover = None;
            // Wrapped again with the tables as shown now.
            if self.wrap.take().is_some() {
                self.sync_wrap();
            }
        }
        changed
    }

    /// The tables laid out for the text as it is, if any are shown.
    fn tables(&self) -> Option<std::rc::Rc<table::Laid>> {
        let finder = self.table_finder.as_ref()?;
        let o = self.table_options;
        // Soft wrap leaves tables whole even when they aren't drawn
        // lined up.
        if !o.align && !o.markers && !self.soft_wrap {
            return None;
        }
        let version = self.buffer.version();
        if let Some((v, laid)) = &*self.table_cache.borrow()
            && *v == version
        {
            return Some(laid.clone());
        }
        let rope = self.buffer.rope().clone();
        let laid = std::rc::Rc::new(table::lay_out(&rope, finder(&rope), o));
        self.table_cache.replace(Some((version, laid.clone())));
        Some(laid)
    }

    /// The tables' markers clicked since last asked (D-1092).
    pub fn take_table_clicks(&mut self) -> Vec<table::TableClick> {
        std::mem::take(&mut self.table_clicks)
    }

    /// Where char column `col` of `line` is drawn (window px), with the
    /// line's inserts before it.
    fn drawn_x(&self, line: usize, col: usize) -> f32 {
        let text = self.buffer.line(line);
        let b: usize = text.chars().take(col).map(char::len_utf8).sum();
        let d = self.display(line);
        let n = if d.is_empty() {
            text[..b.min(text.len())].chars().count()
        } else {
            let db = d.text_pos(b).min(d.text.len());
            d.text[..db].chars().count()
        };
        self.text_x() + n as f32 * self.char_w
    }

    /// A table's column markers on the row over `line` (D-1092, D-1095):
    /// each column's and its rect, the row's height from the pipe before
    /// it to the one after (their middles), the bar along its bottom.
    fn column_marker_rects(&self, laid: &table::Laid, line: usize) -> Vec<(usize, Rect)> {
        let Some(bars) = laid.bars.get(&line).filter(|_| laid.options.markers) else {
            return Vec::new();
        };
        let row = self.row_of(line).saturating_sub(1);
        let y = self.bounds.y + row as f32 * self.line_h - self.scroll_y;
        let half = self.char_w / 2.0;
        bars.iter()
            .enumerate()
            .map(|(k, r)| {
                let x0 = self.drawn_x(line, r.start) + half;
                let x1 = self.drawn_x(line, r.end) + half;
                (k, Rect::new(x0, y, (x1 - x0).max(2.0), self.line_h))
            })
            .collect()
    }

    /// Where a column bar is drawn in its marker's rect: 2 px over the
    /// row's bottom, as IntelliJ's block inlay over the table's padding.
    fn column_bar_y(&self, r: Rect, s: f32) -> f32 {
        ((r.y + r.h - table::BAR - 2.0) * s).round() / s
    }

    /// A table row's marker's rect (D-1092): the room kept before it.
    fn row_marker_rect(&self, laid: &table::Laid, line: usize) -> Option<Rect> {
        let ins = laid.inserts.get(&line)?.iter().find(|i| i.handle)?;
        let text = self.buffer.line(line);
        let col = text[..ins.byte.min(text.len())].chars().count();
        let x = self.drawn_x(line, col) - (table::HANDLE_COLS as f32) * self.char_w;
        let y = self.bounds.y + self.row_of(line) as f32 * self.line_h - self.scroll_y;
        Some(Rect::new(x, y, self.char_w, self.line_h))
    }

    /// Where a row bar is drawn in its marker's rect: its middle.
    fn row_bar_x(&self, r: Rect, s: f32) -> f32 {
        ((r.x + (r.w - table::BAR) / 2.0) * s).round() / s
    }

    /// The table marker under `pos` (D-1092): its table's first line,
    /// which marker, and its rect.
    fn table_marker_at(&self, pos: (f32, f32)) -> Option<(usize, table::TableMarker, Rect)> {
        let laid = self.tables().filter(|l| l.options.markers)?;
        if !contains(&self.text_rect(), pos) {
            return None;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        let (hint, (line, sub)) = {
            let f = self.folded();
            (f.hint_at(row).map(|h| h.0), f.locate(row))
        };
        if let Some(line) = hint {
            return self
                .column_marker_rects(&laid, line)
                .into_iter()
                .find(|(_, r)| contains(r, pos))
                .map(|(k, r)| (line, table::TableMarker::Column(k), r));
        }
        if sub != 0 {
            return None;
        }
        let (t, r) = laid.row_at(line)?;
        // The delimiter row's piece of the bar isn't a marker.
        if t.rows[r].rule {
            return None;
        }
        let rect = self.row_marker_rect(&laid, line)?;
        contains(&rect, pos).then_some((t.first_line, table::TableMarker::Row(r), rect))
    }

    /// A marker pressed (D-1092): its click for the owner, with where its
    /// actions put the caret, and the bar's piece to put a toolbar by.
    fn table_marker_click(&mut self, pos: (f32, f32), double: bool) -> bool {
        let Some((first, marker, anchor)) = self.table_marker_at(pos) else {
            return false;
        };
        let Some(laid) = self.tables() else {
            return false;
        };
        let Some((t, _)) = laid.row_at(first) else {
            return false;
        };
        let (r, k) = match marker {
            table::TableMarker::Column(k) => (0, k),
            table::TableMarker::Row(r) => (r, 0),
        };
        let caret = table::cell_text_start(&self.buffer.rope(), first + r, &t.rows[r], k);
        let anchor = match marker {
            table::TableMarker::Column(_) => {
                let y = self.column_bar_y(anchor, 1.0);
                Rect::new(anchor.x, y, anchor.w, table::BAR)
            }
            table::TableMarker::Row(_) => {
                let x = self.row_bar_x(anchor, 1.0);
                Rect::new(x, anchor.y, table::BAR, anchor.h)
            }
        };
        self.table_clicks.push(table::TableClick {
            first_line: first,
            marker,
            anchor,
            caret,
            double,
        });
        true
    }

    /// The mouse over a table marker (or off them): it lights up.
    fn set_table_hover(&mut self, cx: &mut EventCx, pos: Option<(f32, f32)>) {
        let over = pos.and_then(|p| self.table_marker_at(p));
        let key = over.map(|(l, m, _)| (l, m));
        if key == self.table_hover {
            return;
        }
        // A column's piece reaches half the bar into its neighbours.
        let wide = |r: Rect| {
            let h = table::BAR / 2.0;
            Rect::new(r.x - h, r.y, r.w + table::BAR, r.h)
        };
        if let Some((_, _, r)) = over {
            cx.set_needs_display_in(wide(r));
        }
        if let Some((first, m)) = self.table_hover
            && let Some(laid) = self.tables()
        {
            let old = match m {
                table::TableMarker::Column(k) => self
                    .column_marker_rects(&laid, first)
                    .into_iter()
                    .find(|(c, _)| *c == k)
                    .map(|(_, r)| r),
                table::TableMarker::Row(r) => self.row_marker_rect(&laid, first + r),
            };
            match old {
                Some(r) => cx.set_needs_display_in(wide(r)),
                None => cx.set_needs_display(),
            }
        }
        self.table_hover = key;
    }

    /// The line a hint marker is on now.
    fn hint_line(&self, marker: usize) -> Option<usize> {
        let r = self.buffer.marker(marker)?;
        Some(self.buffer.char_to_line_col(r.start).0)
    }

    /// The hints' pieces clicked since last asked: (line, piece).
    pub fn take_hint_clicks(&mut self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.hint_clicks)
    }

    /// The hint piece under `pos`, if any: (line, piece).
    fn hint_part_at(&self, pos: (f32, f32)) -> Option<(usize, usize)> {
        if self.line_hints.is_empty() || !contains(&self.text_rect(), pos) {
            return None;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        let (line, ..) = self.folded().hint_at(row)?;
        let x = pos.0 - self.hint_x(line);
        let spans = self.hint_spans.borrow();
        let i = spans
            .get(&line)?
            .iter()
            .position(|(a, b)| x >= *a && x < *b)?;
        Some((line, i))
    }

    /// Where a line's hints start (window px): under its text's indent.
    fn hint_x(&self, line: usize) -> f32 {
        let lead = self
            .buffer
            .rope()
            .line(line)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        self.text_x() + self.display_col(line, lead) as f32 * self.char_w
    }

    /// The hints over lines on `rows` (row, line) (D-481): their pieces in
    /// the line numbers' size, muted (the hovered one in the text's
    /// colour), each icon before its text, from the line's indent.
    fn draw_hints(&mut self, cx: &mut DrawCx, rows: &[(usize, usize)], clip: Rect) {
        if rows.is_empty() {
            return;
        }
        let s = cx.scale;
        let style = self.number_style();
        let parts_of: HashMap<usize, Vec<HintPart>> = self
            .line_hints
            .iter()
            .filter_map(|(m, p)| Some((self.hint_line(*m)?, p.clone())))
            .collect();
        let tables = self.tables().filter(|l| l.options.markers);
        cx.scene.push_clip(clip);
        for &(row, line) in rows {
            let y = self.bounds.y + row as f32 * self.line_h - self.scroll_y;
            if !cx.scene.shows(Rect::new(clip.x, y, clip.w, self.line_h)) {
                continue;
            }
            // The right margin and a separator over its line (D-589).
            if let Some(col) = self.visuals.right_margin {
                let x = ((self.text_x() + col as f32 * self.char_w) * s).round() / s;
                cx.scene.quad(Quad::fill(
                    Rect::new(x, y, (1.0 / s).max(1.0), self.line_h),
                    theme::EDITOR_RIGHT_MARGIN.get(),
                ));
            }
            if line > 0 && self.separators.binary_search(&line).is_ok() {
                cx.scene.quad(Quad::fill(
                    Rect::new(clip.x, y, clip.w, (1.0 / s).max(1.0)),
                    theme::EDITOR_SEPARATOR.get(),
                ));
            }
            // A table's column markers (D-1092, D-1095), as IntelliJ's: a
            // bar with a piece a column, each reaching half the bar's
            // thickness into its neighbours (translucent, so they show
            // lighter where they meet), the hovered one blue, and a dot at
            // each pipe.
            if let Some(laid) = &tables {
                let bars = self.column_marker_rects(laid, line);
                let half = table::BAR / 2.0;
                for &(k, r) in &bars {
                    let hovered = self.table_hover == Some((line, table::TableMarker::Column(k)));
                    let color = if hovered {
                        theme::TABLE_MARKER_HOVER.get()
                    } else {
                        theme::TABLE_MARKER.get()
                    };
                    let by = self.column_bar_y(r, s);
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(r.x - half, by, r.w + table::BAR, table::BAR),
                            color,
                        )
                        .rounded(half),
                    );
                }
                if let Some(&(_, last)) = bars.last() {
                    let by = self.column_bar_y(last, s);
                    let joints = bars.iter().map(|(_, r)| r.x).chain([last.x + last.w]);
                    for x in joints {
                        cx.scene.quad(
                            Quad::fill(
                                Rect::new(x - half, by, table::BAR, table::BAR),
                                theme::TABLE_MARKER.get(),
                            )
                            .rounded(half),
                        );
                    }
                }
            }
            let Some(parts) = parts_of.get(&line) else {
                continue;
            };
            let x0 = self.hint_x(line);
            let mut x = 0.0;
            let mut spans = Vec::with_capacity(parts.len());
            for (i, part) in parts.iter().enumerate() {
                let start = x;
                let color = if self.hint_hover == Some((line, i)) {
                    theme::TEXT.get()
                } else {
                    theme::TEXT_MUTED.get()
                };
                if let Some(icon) = &part.icon {
                    let iy = ((y + (self.line_h - HINT_ICON) / 2.0) * s).round() / s;
                    cx.text
                        .paint_icon(cx.scene, icon, (x0 + x, iy), HINT_ICON, 0.8);
                    x += HINT_ICON + 3.0;
                }
                let l = cx.text.shape_line(&part.text, &[], color, &style, s);
                let ly = ((y + (self.line_h - l.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, &l, (x0 + x, ly));
                x += l.width / s;
                spans.push((start, x));
                x += HINT_GAP;
            }
            self.hint_spans.borrow_mut().insert(line, spans);
        }
        cx.scene.pop_clip();
    }

    /// Whether `pos` is on a hint row (D-481), in the text's area.
    fn on_hint_row(&self, pos: (f32, f32)) -> bool {
        let tables = self.table_finder.is_some() && self.table_options.markers;
        if (self.line_hints.is_empty() && !tables) || !contains(&self.text_rect(), pos) {
            return false;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        self.folded().hint_at(row).is_some()
    }

    /// The hint row's rect over `line`.
    fn hint_row_rect(&self, line: usize) -> Rect {
        let row = self.row_of(line).saturating_sub(1);
        let y = self.bounds.y + row as f32 * self.line_h - self.scroll_y;
        let t = self.text_rect();
        Rect::new(t.x, y, t.w, self.line_h)
    }

    /// The mouse over a hint piece (or off them): it brightens, the hand
    /// shows.
    fn set_hint_hover(&mut self, cx: &mut EventCx, pos: Option<(f32, f32)>) {
        let over = pos.and_then(|p| self.hint_part_at(p));
        if over == self.hint_hover {
            return;
        }
        for (line, _) in [self.hint_hover, over].into_iter().flatten() {
            cx.set_needs_display_in(self.hint_row_rect(line));
        }
        self.hint_hover = over;
    }

    pub fn annotations_shown(&self) -> bool {
        self.annotation_open
    }

    /// The blame column's width as far as it's open; closed, its labels
    /// go.
    fn sync_annotation_w(&mut self) {
        if self.annotations.is_some() {
            self.annotation_full =
                (self.annotation_chars as f32 * self.number_char_w() + 16.0).ceil();
        }
        let open = self.annotation_openness();
        self.annotation_w = (self.annotation_full * open).round();
        if !self.annotation_open && self.annotation_p >= 1.0 {
            self.annotations = None;
            self.annotation_full = 0.0;
            self.annotation_chars = 0;
            self.annotation_w = 0.0;
        }
    }

    /// How opaque the blame labels are: as far as the column is open,
    /// so they fade with the slide (D-484).
    fn annotation_alpha(&self) -> f32 {
        self.annotation_openness()
    }

    /// Where the blame labels start (window px): carried by the column's
    /// edge as it slides, so they come in from the left with it (D-484).
    fn annotation_text_x(&self) -> f32 {
        self.bounds.x + 8.0 + (self.annotation_w - self.annotation_full)
    }

    /// A character's width in the line numbers' size: as shaped once
    /// measured, else scaled from the text's.
    fn number_char_w(&self) -> f32 {
        if self.number_cw > 0.0 {
            return self.number_cw;
        }
        self.char_w * self.number_style().size / self.style.size.max(1.0)
    }

    /// A frame of the blame column opening or closing: the whole editor
    /// repainted (its text moves). Whether it's still moving.
    fn step_annotations(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        if self.annotation_p >= 1.0 {
            return false;
        }
        // A move takes the slide's time for the whole way, less for part
        // of it (reversed midway), but not under a quarter.
        let target = if self.annotation_open { 1.0 } else { 0.0 };
        let span = (target - self.annotation_from).abs().max(0.25);
        self.annotation_p = (self.annotation_p + dt / (BLAME_SLIDE * span)).min(1.0);
        self.sync_annotation_w();
        cx.set_needs_display();
        self.annotation_p < 1.0
    }

    /// Breakpoints to show (D-167). Returns the rows to repaint.
    pub fn set_breakpoints(&mut self, marks: Vec<BreakpointMark>) -> Vec<Rect> {
        if marks == self.breakpoints {
            return Vec::new();
        }
        // Only rows whose mark changed.
        let at = |v: &[BreakpointMark], l: usize| v.iter().find(|m| m.line == l).map(|m| m.kind);
        let mut lines: Vec<usize> = self
            .breakpoints
            .iter()
            .chain(&marks)
            .map(|m| m.line)
            .filter(|&l| at(&self.breakpoints, l) != at(&marks, l))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        self.breakpoints = marks;
        lines.into_iter().map(|l| self.row_rect(l)).collect()
    }

    /// Bookmarks to show (D-251), by line, each with its mnemonic if it
    /// has one (D-905). Returns the rows to repaint.
    pub fn set_bookmarks(&mut self, mut lines: Vec<(usize, Option<char>)>) -> Vec<Rect> {
        lines.sort_unstable();
        lines.dedup_by_key(|b| b.0);
        if lines == self.bookmarks {
            return Vec::new();
        }
        let mut changed: Vec<usize> = self
            .bookmarks
            .iter()
            .filter(|l| !lines.contains(l))
            .chain(lines.iter().filter(|l| !self.bookmarks.contains(l)))
            .map(|b| b.0)
            .collect();
        changed.sort_unstable();
        changed.dedup();
        self.bookmarks = lines;
        changed.into_iter().map(|l| self.row_rect(l)).collect()
    }

    /// The bookmarks as they are now (moved by edits), with their
    /// mnemonics.
    pub fn bookmarks(&self) -> &[(usize, Option<char>)] {
        &self.bookmarks
    }

    /// The selection Extend or Shrink Selection makes, done when that
    /// action comes to the editor (D-251).
    pub fn prepare_selection(&mut self, range: Range<usize>) {
        self.pending_selection = Some(range);
    }

    /// The line blocks Move Statement swaps, done when that action comes
    /// to the editor (D-251).
    pub fn prepare_swap(
        &mut self,
        upper: std::ops::RangeInclusive<usize>,
        lower: std::ops::RangeInclusive<usize>,
    ) {
        self.pending_swap = Some((upper, lower));
    }

    /// Bookmarks and breakpoints on two swapped blocks of lines go with
    /// them (Move Line and Move Statement, D-251); those between shift by
    /// the difference in the blocks' lengths.
    fn swap_marks(
        &mut self,
        upper: &std::ops::RangeInclusive<usize>,
        lower: &std::ops::RangeInclusive<usize>,
    ) {
        let (u0, u1, l0, l1) = (*upper.start(), *upper.end(), *lower.start(), *lower.end());
        let map = |l: usize| -> usize {
            if (u0..=u1).contains(&l) {
                l + (l1 - u1)
            } else if (l0..=l1).contains(&l) {
                l - (l0 - u0)
            } else if l > u1 && l < l0 {
                (l as isize + (l1 - l0) as isize - (u1 - u0) as isize) as usize
            } else {
                l
            }
        };
        for (l, _) in &mut self.bookmarks {
            *l = map(*l);
        }
        self.bookmarks.sort_unstable();
        for m in &mut self.breakpoints {
            m.line = map(m.line);
        }
    }

    /// The language's comment syntax (live templates' `lineCommentStart()`
    /// and the others, D-644).
    pub fn comment_tokens(&self) -> &CommentTokens {
        &self.comments
    }

    /// The language's comment syntax, for ⌘/ and ⌥⌘/ (D-251).
    pub fn set_comment_tokens(&mut self, tokens: CommentTokens) {
        // Regions are found by comments (D-590).
        *self.regions.borrow_mut() = None;
        self.comments = tokens;
    }

    /// Comment with Line Comment (⌘/), or with block comments around the
    /// lines' text for a language without line comments (D-251).
    fn comment_lines(&mut self) {
        if let Some((open, close)) = self.comments.line_wrap.clone() {
            self.toggle_wrapped_comment(&open, &close);
        } else if let Some(token) = self.comments.line.clone() {
            self.buffer.toggle_line_comment(&token);
        } else if let Some((open, close)) = self.comments.block.clone() {
            // The caret's line's text (past its indent), or the selection.
            if self.buffer.sel.is_empty() {
                let (line, _) = self.buffer.char_to_line_col(self.buffer.caret());
                let text = self.buffer.line(line);
                let indent = text.chars().take_while(|c| c.is_whitespace()).count();
                let start = self.buffer.line_col_to_char(line, indent);
                let end = self.buffer.line_col_to_char(line, text.chars().count());
                if start == end {
                    return;
                }
                self.buffer.set_caret(start, false);
                self.buffer.set_caret(end, true);
            }
            self.buffer.toggle_block_comment(&open, &close);
        }
    }

    /// ⌘/ with a line comment that closes (S19): each line of the
    /// selection (or the caret's) wrapped in `open` … `close` past its
    /// indent, or, when they all are, unwrapped; one undo step.
    fn toggle_wrapped_comment(&mut self, open: &str, close: &str) {
        let (a, b) = {
            let s = self.buffer.sel;
            let (lo, hi) = (s.anchor.min(s.head), s.anchor.max(s.head));
            let first = self.buffer.char_to_line_col(lo).0;
            let mut last = self.buffer.char_to_line_col(hi).0;
            // A selection ending at a line's start leaves that line out.
            if hi > lo && self.buffer.char_to_line_col(hi).1 == 0 && last > first {
                last -= 1;
            }
            (first, last)
        };
        let lines: Vec<(usize, String)> = (a..=b)
            .map(|l| {
                (
                    l,
                    self.buffer
                        .line(l)
                        .trim_end_matches(['\n', '\r'])
                        .to_string(),
                )
            })
            .collect();
        let code: Vec<&(usize, String)> =
            lines.iter().filter(|(_, t)| !t.trim().is_empty()).collect();
        if code.is_empty() {
            return;
        }
        let wrapped = |t: &str| {
            let t = t.trim();
            t.starts_with(open) && t.ends_with(close) && t.len() >= open.len() + close.len()
        };
        let unwrap = code.iter().all(|(_, t)| wrapped(t));
        let mut edits = Vec::new();
        for (l, t) in code {
            let indent = t.chars().take_while(|c| c.is_whitespace()).count();
            let start = self.buffer.line_col_to_char(*l, indent);
            let end = self.buffer.line_col_to_char(*l, t.chars().count());
            let body = t.trim();
            let new = if unwrap {
                body[open.len()..body.len() - close.len()].to_string()
            } else {
                format!("{open}{body}{close}")
            };
            edits.push((start..end, new));
        }
        let caret = self.buffer.caret();
        self.buffer.apply_edits(edits, caret);
    }

    /// Comment with Block Comment (⌥⌘/), or line comments for a language
    /// without block comments (D-251).
    fn comment_block(&mut self) {
        if let Some((open, close)) = self.comments.block.clone() {
            self.buffer.toggle_block_comment(&open, &close);
        } else if let Some(token) = self.comments.line.clone() {
            self.buffer.toggle_line_comment(&token);
        }
    }

    /// The breakpoints as they are now (moved by edits).
    pub fn breakpoints(&self) -> &[BreakpointMark] {
        &self.breakpoints
    }

    /// Clicks on line numbers since the last call: (line, right button).
    /// A click on a line number, as if made (owners' tests: winit's
    /// mouse events can't be made there).
    #[doc(hidden)]
    pub fn push_gutter_click(&mut self, c: GutterClick) {
        self.gutter_clicks.push(c);
    }

    /// ⌥-clicks in the text since the last call (S19): their places.
    pub fn take_alt_clicks(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.alt_clicks)
    }

    /// Lines the execution line was dragged to since the last call (S22):
    /// the owner sets the execution point there.
    pub fn take_execution_moves(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.exec_moves)
    }

    /// Breakpoints dragged since the last call (S22): (from, to, copied).
    pub fn take_breakpoint_moves(&mut self) -> Vec<(usize, usize, bool)> {
        std::mem::take(&mut self.bp_moves)
    }

    /// A drag of the execution line's number, as the mouse would (owners'
    /// tests): from its line to `to`, let go.
    #[doc(hidden)]
    pub fn drag_execution_for_tests(&mut self, to: usize) {
        if let Some(from) = self.execution_line
            && from != to
        {
            self.exec_moves.push(to);
        }
    }

    /// Text dragged out of the editor and let go elsewhere since the last
    /// call (S22).
    pub fn take_text_drops(&mut self) -> Vec<TextDrop> {
        std::mem::take(&mut self.text_drops)
    }

    /// Text dragged from another editor let go at `at` (S23, IntelliJ's
    /// drag between editors): inserted at the character there and
    /// selected, as one undo step. False if `at` isn't over the text or
    /// the file can't be edited.
    /// The character a drop at `at` would go before, if `at` is over the
    /// text.
    pub fn drop_point(&self, at: (f32, f32)) -> Option<usize> {
        contains(&self.text_rect(), at).then(|| self.hit(at.0, at.1, 1.0))
    }

    pub fn drop_text(&mut self, at: (f32, f32), text: &str) -> bool {
        if !contains(&self.text_rect(), at) || self.buffer.read_only() {
            return false;
        }
        let to = self.hit(at.0, at.1, 1.0);
        let n = text.chars().count();
        self.buffer
            .apply_edits(vec![(to..to, text.to_string())], to + n);
        self.buffer.set_selections(&[Selection {
            anchor: to,
            head: to + n,
        }]);
        true
    }

    /// The caret where a dragged selection would go, to draw and repaint.
    fn drop_caret_rect(&self) -> Option<Rect> {
        self.drop_caret_rect_of(self.text_drag.as_ref()?)
    }

    fn drop_caret_rect_of(&self, d: &TextDrag) -> Option<Rect> {
        let r = self.char_rect(d.drop?);
        Some(Rect::new(r.x - 1.0, r.y, 2.0, r.h))
    }

    pub fn take_gutter_clicks(&mut self) -> Vec<GutterClick> {
        std::mem::take(&mut self.gutter_clicks)
    }

    /// The line execution stopped on (`None`: not stopped here). Returns
    /// the rows to repaint.
    /// The line execution is stopped at, if any.
    pub fn execution_line(&self) -> Option<usize> {
        self.execution_line
    }

    pub fn set_execution_line(&mut self, line: Option<usize>) -> Vec<Rect> {
        if line == self.execution_line {
            return Vec::new();
        }
        let rects = self
            .execution_line
            .iter()
            .chain(&line)
            .map(|&l| self.row_rect(l))
            .collect();
        self.execution_line = line;
        rects
    }

    /// The problem drawn after `line` (D-598): the caret's line's, an
    /// error before a warning, its first line; not with several carets.
    pub fn inline_problem(&self, line: usize) -> Option<&EditorDiagnostic> {
        if self.visuals.after_caret_line != AfterCaretLine::Problem || !self.on_caret_line(line) {
            return None;
        }
        let on = self.diagnostics.iter().filter(|d| d.line == line);
        on.clone().find(|d| d.error).or_else(|| on.clone().next())
    }

    /// Whether `line` is the caret's, with one caret.
    fn on_caret_line(&self, line: usize) -> bool {
        !self.buffer.has_extra_carets()
            && self.buffer.char_to_line_col(self.buffer.caret()).0 == line
    }

    /// The caret line's blame (D-1152): `line`'s, from whoever knows it
    /// (`None`: not known). Drawn after the line while the caret is on
    /// it, if `Visuals::after_caret_line` is `Blame`. Returns the rows to
    /// repaint.
    pub fn set_caret_blame(&mut self, blame: Option<(usize, String)>) -> Vec<Rect> {
        if blame == self.caret_blame {
            return Vec::new();
        }
        let rows = self
            .caret_blame
            .iter()
            .chain(&blame)
            .map(|(l, _)| self.row_rect(*l))
            .collect();
        self.caret_blame = blame;
        rows
    }

    /// The blame drawn after `line`, if any (D-1152).
    pub fn inline_blame(&self, line: usize) -> Option<&str> {
        if self.visuals.after_caret_line != AfterCaretLine::Blame || !self.on_caret_line(line) {
            return None;
        }
        self.caret_blame
            .as_ref()
            .filter(|(l, _)| *l == line)
            .map(|(_, t)| t.as_str())
    }

    /// The caret line's text drawn after it, its colour, and whether it's
    /// its blame (italic) rather than its problem's first line.
    fn after_caret_text(&self, line: usize) -> Option<(&str, Color, bool)> {
        if let Some(d) = self.inline_problem(line) {
            let color = match d.look() {
                Look::Error | Look::Auto => ERROR.get(),
                Look::Warning => theme::WARNING.get(),
                _ => d.underline().0,
            };
            return Some((d.message.lines().next().unwrap_or("").trim(), color, false));
        }
        self.inline_blame(line)
            .map(|t| (t, theme::EDITOR_INLINE_BLAME.get(), true))
    }

    /// The caret line's blame's line once the mouse has rested on it for
    /// `delay` (D-1152): for a popup about its commit.
    pub fn inline_blame_hovered(&self, delay: std::time::Duration) -> Option<usize> {
        let since = self.caret_blame_hover?;
        let (line, _) = self.caret_blame.as_ref()?;
        (since.elapsed() >= delay && self.inline_blame(*line).is_some()).then_some(*line)
    }

    /// Where the caret line's blame is drawn (window px), if it is.
    pub fn inline_blame_rect(&self) -> Option<Rect> {
        let (row, x0, x1) = self.caret_blame_span?;
        let (line, _) = self.caret_blame.as_ref()?;
        self.inline_blame(*line)?;
        let y = self.bounds.y + row as f32 * self.line_h - self.scroll_y;
        Some(Rect::new(self.text_x() + x0, y, x1 - x0, self.line_h))
    }

    /// The mouse over the caret line's blame or not (D-1152); a frame when
    /// the popup's delay is up.
    fn set_inline_blame_hover(&mut self, cx: &mut EventCx, pos: Option<(f32, f32)>) {
        let over = pos.is_some_and(|p| {
            contains(&self.content_rect(), p)
                && self.inline_blame_rect().is_some_and(|r| contains(&r, p))
        });
        if over == self.caret_blame_hover.is_some() {
            return;
        }
        self.caret_blame_hover = over.then(Instant::now);
        if over {
            let b = self.bounds;
            cx.set_needs_display_in_at(
                Rect::new(b.x, b.y, 1.0, 1.0),
                Instant::now() + ANNOTATION_HOVER_DELAY,
            );
        }
    }

    /// The places related to the error at the caret (S21: a borrow and
    /// where it's used later): each highlighted with its label at the end
    /// of its line, a bracket in the margin from the first to the last.
    /// Returns the rows to repaint.
    pub fn set_related(&mut self, mut marks: Vec<RelatedMark>) -> Vec<Rect> {
        marks.sort_by_key(|m| (m.range.start, m.range.end));
        if marks == self.related {
            return Vec::new();
        }
        let mut rows: Vec<Rect> = Vec::new();
        for set in [&self.related, &marks] {
            if let Some((a, b)) = self.related_lines(set) {
                rows.extend((a..=b).map(|l| self.row_rect(l)));
            }
        }
        self.related = marks;
        rows
    }

    pub fn related(&self) -> &[RelatedMark] {
        &self.related
    }

    /// The first and last lines `marks` are on.
    fn related_lines(&self, marks: &[RelatedMark]) -> Option<(usize, usize)> {
        let len = self.buffer.len_chars();
        let line = |c: usize| self.buffer.char_to_line_col(c.min(len)).0;
        let first = marks.iter().map(|m| line(m.range.start)).min()?;
        let last = marks.iter().map(|m| line(m.range.end)).max()?;
        Some((first, last))
    }

    /// Values at the end of lines while stopped (`x = 42`). Returns the
    /// rows to repaint.
    /// Values in parts (S22): as [`set_debug_values`], each part drawn on
    /// its own (changed ones in their colour) and clickable.
    pub fn set_debug_value_parts(&mut self, parts: Vec<DebugValue>) -> Vec<Rect> {
        let values: Vec<(usize, String)> = parts
            .iter()
            .map(|v| {
                let t: Vec<&str> = v.parts.iter().map(|p| p.text.as_str()).collect();
                (v.line, t.join(VALUE_GAP))
            })
            .collect();
        // The rows whose parts differ (a changed mark, not only the
        // text), each once.
        let mut lines: Vec<usize> = self
            .debug_parts
            .iter()
            .chain(&parts)
            .filter(|v| {
                self.debug_parts.iter().find(|o| o.line == v.line)
                    != parts.iter().find(|n| n.line == v.line)
            })
            .map(|v| v.line)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        self.debug_parts = parts;
        self.debug_values = values;
        lines.into_iter().map(|l| self.row_rect(l)).collect()
    }

    /// A collapsed fold's delimiters (D-216): the opening one ending its
    /// first line (its byte there; it goes in the chip), and its last line
    /// if that's only a closing delimiter (`}`, `});`, `*/`), not a folded
    /// run's last comment or import.
    fn fold_delimiters(&self, line: usize, last: usize) -> (Option<(usize, char)>, Option<String>) {
        let text = self.buffer.line(line);
        let head = text.trim_end();
        let open = head
            .chars()
            .last()
            .filter(|c| matches!(c, '{' | '(' | '['))
            .map(|c| (head.len() - c.len_utf8(), c));
        let close = self.buffer.line(last);
        let close = close.trim();
        let close = (!close.is_empty() && !close.chars().any(char::is_alphanumeric))
            .then(|| close.to_string());
        (open, close)
    }

    /// Where `line` ends on screen (window px): past its text, or past
    /// its fold's chip when it's a collapsed fold's first line (the
    /// editor's font is monospaced). What's drawn after a line (debug
    /// values, its problem, related places' labels) starts there.
    fn line_end_x(&self, line: usize) -> f32 {
        let end = self.char_rect(self.buffer.line_col_to_char(line, usize::MAX));
        let text_end = end.x;
        let Some(last) = self.collapsed().iter().find(|f| f.1 == line).map(|f| f.2) else {
            return text_end;
        };
        let (open, close) = self.fold_delimiters(line, last);
        let x0 = match open {
            Some((byte, _)) => {
                let col = self.buffer.line(line)[..byte].chars().count();
                self.char_rect(self.buffer.line_col_to_char(line, col)).x
            }
            None => text_end + 4.0,
        };
        let chars = 3 + usize::from(open.is_some()) + close.map_or(0, |c| c.chars().count());
        text_end.max(x0 - 1.0 + chars as f32 * self.char_w + 6.0)
    }

    /// The value part at `pos` (S22), and where it is: after its line's
    /// text (or its fold's chip), three columns on, the parts a gap apart (the editor's font
    /// is monospaced).
    fn value_part_at(&self, pos: (f32, f32)) -> Option<(String, Rect)> {
        if self.debug_parts.is_empty() {
            return None;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        let line = self.line_of_row(row);
        let v = self.debug_parts.iter().find(|v| v.line == line)?;
        let end = self.buffer.line_col_to_char(line, usize::MAX);
        let r = self.char_rect(end);
        let mut x = self.line_end_x(line) + 3.0 * self.char_w;
        for (i, p) in v.parts.iter().enumerate() {
            if i > 0 {
                x += VALUE_GAP.len() as f32 * self.char_w;
            }
            let w = p.text.chars().count() as f32 * self.char_w;
            if pos.0 >= x && pos.0 < x + w && !p.expr.is_empty() {
                return Some((p.expr.clone(), Rect::new(x, r.y, w, r.h)));
            }
            x += w;
        }
        None
    }

    /// Values' parts clicked since the last call (S22): their
    /// expressions, and where they were drawn (window px).
    pub fn take_value_clicks(&mut self) -> Vec<(String, Rect)> {
        std::mem::take(&mut self.value_clicks)
    }

    pub fn set_debug_values(&mut self, values: Vec<(usize, String)>) -> Vec<Rect> {
        self.debug_parts = values
            .iter()
            .map(|(l, t)| DebugValue {
                line: *l,
                parts: vec![ValuePart {
                    text: t.clone(),
                    ..Default::default()
                }],
            })
            .collect();
        self.set_debug_values_text(values)
    }

    fn set_debug_values_text(&mut self, values: Vec<(usize, String)>) -> Vec<Rect> {
        if values == self.debug_values {
            return Vec::new();
        }
        // Only rows whose value changed.
        let at = |v: &[(usize, String)], l: usize| {
            v.iter()
                .filter(|x| x.0 == l)
                .map(|x| x.1.clone())
                .collect::<Vec<_>>()
        };
        let mut lines: Vec<usize> = self
            .debug_values
            .iter()
            .chain(&values)
            .map(|v| v.0)
            .filter(|&l| at(&self.debug_values, l) != at(&values, l))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        self.debug_values = values;
        lines.into_iter().map(|l| self.row_rect(l)).collect()
    }

    /// The line-number column (window px) for a click there.
    fn in_numbers(&self, pos: (f32, f32)) -> bool {
        let b = self.bounds;
        let g = self.gutter_width();
        self.gutter
            && pos.0 >= b.x + self.annotation_w
            && pos.0 < b.x + g - self.fold_w() - self.number_right() + 2.0
            && pos.1 >= b.y
            && pos.1 < b.y + b.h
    }

    /// The line whose number is under `pos`, if any (D-242, D-243).
    fn number_line(&self, pos: (f32, f32)) -> Option<usize> {
        if !self.in_numbers(pos) {
            return None;
        }
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        Some(self.line_of_row(row)).filter(|&l| l < self.buffer.line_count())
    }

    /// A right-click in the text since the last call: where (window px),
    /// for the context menu (D-244).
    pub fn take_context_menu(&mut self) -> Option<(f32, f32)> {
        self.context_menu.take()
    }

    /// A right-click on a sticky line since the last call (S19).
    pub fn take_sticky_menu(&mut self) -> Option<(f32, f32)> {
        self.sticky_menu.take()
    }

    /// A click on the problems widget's level since the last call (S19).
    pub fn take_level_menu(&mut self) -> Option<(f32, f32)> {
        self.level_menu.take()
    }

    /// The annotated lines clicked since the last call.
    pub fn take_annotation_clicks(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.annotation_clicks)
    }

    /// Each annotated line's commit key and age (0 newest, 1 oldest), for
    /// the column's backgrounds (D-662). Whether anything changed.
    pub fn set_annotation_shading(
        &mut self,
        keys: Vec<Option<u32>>,
        ages: Vec<Option<f32>>,
    ) -> bool {
        if keys == self.annotation_keys && ages == self.annotation_ages {
            return false;
        }
        self.annotation_keys = keys;
        self.annotation_ages = ages;
        true
    }

    /// The annotation hovered (its line) once the mouse has rested on it
    /// for `delay` (D-662).
    pub fn annotation_hovered(&self, delay: std::time::Duration) -> Option<usize> {
        self.annotation_hover
            .filter(|(_, since)| since.elapsed() >= delay)
            .map(|(l, _)| l)
    }

    /// Where `line`'s annotation is (window px), for a popup about it.
    pub fn annotation_rect(&self, line: usize) -> Rect {
        let r = self.row_rect(line);
        Rect::new(r.x, r.y, self.annotation_w.max(1.0), self.line_h)
    }

    /// Right-clicks on annotations: the line and where (D-662).
    pub fn take_annotation_menus(&mut self) -> Vec<(usize, (f32, f32))> {
        std::mem::take(&mut self.annotation_menus)
    }

    /// The annotation column's line under `pos`, if it has a label.
    fn annotation_line_at(&self, pos: (f32, f32)) -> Option<usize> {
        if self.annotations.is_none()
            || pos.0 >= self.bounds.x + self.annotation_w
            || !contains(&self.content_rect(), pos)
        {
            return None;
        }
        let line =
            self.line_of_row(((pos.1 - self.bounds.y + self.scroll_y) / self.line_h) as usize);
        self.annotations
            .as_ref()
            .is_some_and(|a| a.get(line).is_some_and(Option::is_some))
            .then_some(line)
    }

    /// The mouse over annotation `line` (or none): the hovered commit's
    /// lines light up; the owner's popup waits for the mouse to rest.
    fn set_annotation_hover(&mut self, cx: &mut EventCx, line: Option<usize>) {
        if line == self.annotation_hover.map(|(l, _)| l) {
            return;
        }
        let key_of = |s: &Self, l: Option<usize>| {
            l.and_then(|l| s.annotation_keys.get(l).copied().flatten())
        };
        let (old, new) = (
            key_of(self, self.annotation_hover.map(|(l, _)| l)),
            key_of(self, line),
        );
        self.annotation_hover = line.map(|l| (l, Instant::now()));
        if old != new {
            // The column, where the lit lines are.
            let b = self.bounds;
            cx.set_needs_display_in(Rect::new(b.x, b.y, self.annotation_w.max(1.0), b.h));
        }
        if line.is_some() {
            // A frame when the popup's delay is up.
            let b = self.bounds;
            cx.set_needs_display_in_at(
                Rect::new(b.x, b.y, 1.0, 1.0),
                Instant::now() + ANNOTATION_HOVER_DELAY,
            );
        }
    }

    fn gutter_width(&self) -> f32 {
        if !self.gutter {
            return 0.0;
        }
        let digits = match &self.line_labels {
            Some(l) => l
                .iter()
                .map(|t| t.chars().count())
                .max()
                .unwrap_or(0)
                .max(3),
            None if !self.visuals.line_numbers => 0,
            None => self.buffer.line_count().to_string().len().max(3),
        } as f32;
        digits * self.char_w + 4.0 + self.number_right() + self.annotation_w + self.fold_w()
    }

    fn text_x(&self) -> f32 {
        self.bounds.x + self.gutter_width() + 8.0 - self.scroll_x
    }

    /// How far it scrolls (the last line can rise to the middle).
    pub fn max_scroll_y(&self) -> f32 {
        // Allow scrolling the last line up to the middle of the view
        // (unless it's turned off: then it stops at the bottom, D-182).
        let past = if self.scroll_past_end {
            self.bounds.h / 2.0
        } else {
            self.bounds.h
        };
        (self.row_count() as f32 * self.line_h - past).max(0.0)
    }

    /// Width available to text, logical px (excludes gutter and scrollbar).
    fn text_viewport_width(&self) -> f32 {
        (self.bounds.w - self.gutter_width() - 8.0 - 4.0 - self.right_w()).max(0.0)
    }

    /// Horizontal scrolling only exists when the longest line overflows the
    /// viewport, and stops a little past its end (D-039).
    fn max_scroll_x(&self) -> f32 {
        // Soft wrap: nothing goes past the right edge (D-217) but tables,
        // which it leaves whole (D-1096).
        if self.soft_wrap {
            let widest = self.tables().map_or(0, |l| l.widest);
            if widest == 0 {
                return 0.0;
            }
            return ((widest + 2) as f32 * self.char_w - self.text_viewport_width()).max(0.0);
        }
        let extra = self.inlay_extra.max(self.tables().map_or(0, |l| l.extra));
        let widest = (self.buffer.longest_line_chars() + extra) as f32 * self.char_w;
        (widest + 2.0 * self.char_w - self.text_viewport_width()).max(0.0)
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll_y = self.snap((self.scroll_y + dy).clamp(0.0, self.max_scroll_y()));
        if dx != 0.0 || self.scroll_x != 0.0 {
            self.scroll_x = self.snap((self.scroll_x + dx).clamp(0.0, self.max_scroll_x()));
        }
    }

    /// The row of `line` (window px), gutter to scrollbar. The scrollbar
    /// track is a separate column so its full-height repaints never merge
    /// with row repaints.
    fn row_rect(&self, line: usize) -> Rect {
        let b = self.bounds;
        let y = b.y + self.row_of(line) as f32 * self.line_h - self.scroll_y;
        // All its rows, wrapped (D-217).
        let rows = 1 + self.wrap.as_ref().map_or(0, |w| w.breaks(line).len());
        Rect::new(b.x, y, b.w - self.right_w(), rows as f32 * self.line_h).intersect(&b)
    }

    /// Gutter + text, excluding the scrollbar track.
    fn content_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x, b.y, (b.w - self.right_w()).max(0.0), b.h)
    }

    /// Text area only: excludes the gutter (line numbers don't scroll
    /// horizontally, nor move when lines are inserted) and the track.
    fn text_rect(&self) -> Rect {
        let b = self.bounds;
        let g = self.gutter_width();
        Rect::new(b.x + g, b.y, (b.w - g - self.right_w()).max(0.0), b.h)
    }

    /// Snap a scroll offset to whole device pixels, so moved pixels (blits)
    /// line up exactly with a fresh render.
    fn snap(&self, v: f32) -> f32 {
        if self.cache_scale > 0.0 {
            (v * self.cache_scale).round() / self.cache_scale
        } else {
            v
        }
    }

    /// From `line`'s row to the bottom of the view (excluding the track).
    fn rows_from(&self, line: usize) -> Rect {
        let b = self.bounds;
        let y = (b.y + self.row_of(line) as f32 * self.line_h - self.scroll_y).max(b.y);
        Rect::new(b.x, y, b.w - self.right_w(), (b.y + b.h - y).max(0.0))
    }

    /// The error-stripe mark for `line` (with a pixel of slack).
    fn stripe_mark(&self, line: usize) -> Rect {
        let track = self.track_rect();
        let y = track.y + self.row_of(line) as f32 / self.row_count().max(1) as f32 * track.h;
        Rect::new(track.x, y - 1.0, self.track_w(), 5.0)
    }

    /// Whether the scrollbar's thumb shows: not while all of the text fits
    /// in the view (a log's, D-256; an editor's too, D-344, though it can
    /// still scroll past its end), unless it's scrolled.
    fn shows_thumb(&self) -> bool {
        let content = self.row_count() as f32 * self.line_h;
        scrollbars::shown() && (content > self.bounds.h || self.scroll_y > 0.0)
    }

    /// The scrollbar thumb's top and height in `track`: the view's share of
    /// everything it can show (the text plus the overscroll past its end),
    /// reaching the track's end at the last scroll position (D-135).
    fn thumb(&self, track: Rect) -> (f32, f32) {
        // Clear of the track's ends by `SCROLLBAR_PAD`, as the kit's
        // scroll views.
        let track = Rect::new(
            track.x,
            track.y + SCROLLBAR_PAD,
            track.w,
            (track.h - 2.0 * SCROLLBAR_PAD).max(0.0),
        );
        let max = self.max_scroll_y();
        let total = max + self.bounds.h;
        let h = (self.bounds.h / total * track.h).clamp(24.0_f32.min(track.h), track.h);
        let at = if max > 0.0 {
            self.scroll_y.clamp(0.0, max) / max
        } else {
            0.0
        };
        (track.y + at * (track.h - h), h)
    }

    /// Scroll so the thumb, grabbed `thumb_grab` below its top, sits under
    /// the mouse at `y`.
    fn drag_thumb(&mut self, y: f32) {
        let Some(grab) = self.thumb_grab else {
            return;
        };
        let track = self.track_rect();
        let (_, h) = self.thumb(track);
        let room = track.h - 2.0 * SCROLLBAR_PAD - h;
        let at = if room > 0.0 {
            ((y - grab - (track.y + SCROLLBAR_PAD)) / room).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.momentum.velocity = 0.0;
        self.scroll_y = self.snap(at * self.max_scroll_y());
    }

    /// The columns on the right that don't scroll with the text: the
    /// track, and the minimap if shown.
    fn right_w(&self) -> f32 {
        self.track_w() + if self.minimap { MINIMAP_W } else { 0.0 }
    }

    /// [`right_w`](Self::right_w), for owners placing things over the
    /// text clear of them (a preview's view menu, D-316).
    pub fn right_columns_w(&self) -> f32 {
        self.right_w()
    }

    /// The text area as the horizontal scrollbar sees it: the lines' width
    /// (to where scrolling stops) against the text's own (D-187).
    fn h_geometry(&self) -> Geometry {
        let view = self.text_rect();
        Geometry {
            view,
            content: (view.w + self.max_scroll_x(), view.h),
            offset: (self.scroll_x, 0.0),
        }
    }

    /// The horizontal scrollbar's row across the gutter and text, if it
    /// shows. It's kept out of blits: the bar is fixed while rows move
    /// under it, so the row repaints instead (D-187).
    fn h_bar_row(&self) -> Option<Rect> {
        let t = self.bars.h_track(&self.h_geometry())?;
        let c = self.content_rect();
        Some(Rect::new(c.x, t.y, c.w, t.h))
    }

    /// `r` without the horizontal scrollbar's row: what may be blitted.
    fn above_h_bar(&self, r: Rect) -> Rect {
        match self.h_bar_row() {
            Some(bar) => Rect::new(r.x, r.y, r.w, (r.h.min(bar.y - r.y)).max(0.0)),
            None => r,
        }
    }

    /// Sticky lines at most (0 turns them off) and caret blinking, from
    /// settings (D-160). Returns whether anything changed (repaint the
    /// editor then).
    /// Quick documentation on hover (S19): after `delay`, or never.
    pub fn set_hover_delay(&mut self, delay: Option<std::time::Duration>) {
        self.hover_delay = delay;
    }

    pub fn set_behaviour(&mut self, sticky_max: usize, caret_blink: bool) -> bool {
        if (self.sticky_max, self.caret_blink) == (sticky_max, caret_blink) {
            return false;
        }
        self.sticky_max = sticky_max;
        self.caret_blink = caret_blink;
        self.blink_epoch = Instant::now();
        true
    }

    /// The editor font's size and each line's height (settings, D-160).
    /// Returns whether anything changed (relayout and repaint the editor
    /// then).
    pub fn set_font(&mut self, size: f32, line_height: f32) -> bool {
        let line_height = line_height.max(size + 2.0).round();
        if self.style.size == size && self.line_h == line_height {
            return false;
        }
        self.style.size = size;
        self.style.line_height = line_height / size;
        self.line_h = line_height;
        // Shaped lines and the cell width are for the old font.
        self.cache_scale = 0.0;
        self.lines.clear();
        self.numbers.clear();
        self.line_spans.clear();
        true
    }

    /// The editor's font family (a CSS-style list, the user's first) and
    /// whether it shows ligatures (settings, D-589). Returns whether
    /// anything changed (repaint the editor then).
    pub fn set_typeface(&mut self, family: &str, ligatures: bool) -> bool {
        if self.style.family == family && self.style.ligatures == ligatures {
            return false;
        }
        self.style.family = family.to_string().into();
        self.style.ligatures = ligatures;
        self.cache_scale = 0.0;
        self.lines.clear();
        self.numbers.clear();
        self.line_spans.clear();
        true
    }

    /// What the text shows besides itself (D-589).
    pub fn visuals(&self) -> &Visuals {
        &self.visuals
    }

    /// What the text shows besides itself (D-589). Returns whether it
    /// changed (repaint the editor then).
    pub fn set_visuals(&mut self, mut visuals: Visuals) -> bool {
        // The file's own margin (S21: EditorConfig's max_line_length).
        if let Some(m) = self.margin_override {
            visuals.right_margin = Some(m);
        }
        if self.visuals == visuals {
            return false;
        }
        self.visuals = visuals;
        self.numbers.clear();
        // Fold arrows always (S23): shown without the mouse.
        self.fold_shown = match self.visuals.fold_arrows {
            FoldArrows::Always => 1.0,
            _ if self.gutter_hover => 1.0,
            _ => 0.0,
        };
        true
    }

    /// Whether hints get a row over `line` (where its separator goes).
    fn has_hint_row(&self, line: usize) -> bool {
        self.line_hints
            .iter()
            .any(|(m, _)| self.hint_line(*m) == Some(line))
    }

    /// Whether saving strips trailing spaces (D-593): `Some((all,
    /// keep_caret_lines))`, or not at all.
    /// The file's own right margin (S21: EditorConfig's
    /// `max_line_length`), over the setting's.
    pub fn set_margin_override(&mut self, column: Option<usize>) {
        self.margin_override = column;
        if let Some(m) = column {
            self.visuals.right_margin = Some(m);
            self.numbers.clear();
        }
    }

    /// End the file with a line break when it's saved (`Some(true)`), or
    /// without one (`Some(false)`; S21: EditorConfig's
    /// `insert_final_newline`).
    pub fn set_final_newline(&mut self, final_newline: Option<bool>) {
        self.final_newline = final_newline;
    }

    pub fn set_strip_on_save(&mut self, strip: Option<(bool, bool)>) {
        self.strip_on_save = strip;
    }

    /// Leave ⌘S to the owner (D-593): it saves every file.
    pub fn set_owner_saves(&mut self, on: bool) {
        self.owner_saves = on;
    }

    /// Lines to draw a separator over (functions, D-589), in any order.
    /// Returns whether they changed (repaint the editor then).
    pub fn set_separators(&mut self, mut lines: Vec<usize>) -> bool {
        lines.sort_unstable();
        lines.dedup();
        if lines == self.separators {
            return false;
        }
        self.separators = lines;
        true
    }

    /// The editors' shared font zoom (D-589): ⌘-wheel and pinch change it
    /// when `visuals.zoom_gestures`; the owner applies it to every editor.
    pub fn set_font_zoom(&mut self, zoom: std::rc::Rc<std::cell::Cell<f32>>) {
        self.font_zoom = Some(zoom);
    }

    /// Each line's height (logical px).
    pub fn line_height(&self) -> f32 {
        self.line_h
    }

    /// The editor font's size (logical px).
    pub fn font_size(&self) -> f32 {
        self.style.size
    }

    /// Show or hide the minimap (D-147); repaint the editor after.
    pub fn set_minimap(&mut self, on: bool) {
        self.minimap = on;
    }

    pub fn minimap(&self) -> bool {
        self.minimap
    }

    /// The styles changed (a parse or semantic tokens landed): the
    /// minimap's colours are pulled again. Returns its rect to repaint.
    pub fn styles_changed(&mut self) -> Option<Rect> {
        self.mini_generation += 1;
        self.minimap.then(|| self.minimap_rect())
    }

    /// The minimap column, left of the track.
    fn minimap_rect(&self) -> Rect {
        let b = self.bounds;
        if !self.minimap {
            return Rect::new(b.x + b.w - self.track_w(), b.y, 0.0, b.h);
        }
        Rect::new(b.x + b.w - self.track_w() - MINIMAP_W, b.y, MINIMAP_W, b.h)
    }

    /// How far the minimap itself is scrolled (px): proportionally to the
    /// editor, when the file is taller than it.
    fn mini_scroll(&self) -> f32 {
        let extra = (self.row_count() as f32 * MINI_LINE - self.bounds.h).max(0.0);
        let max = self.max_scroll_y();
        if max > 0.0 {
            // Whole device pixels: at a fraction, its thin blocks land
            // between pixel rows and shimmer as it scrolls (D-202).
            self.snap(self.scroll_y.clamp(0.0, max) / max * extra)
        } else {
            0.0
        }
    }

    /// The slider (the view's lines in the minimap): top and height.
    fn mini_slider(&self) -> (f32, f32) {
        let m = self.minimap_rect();
        let top = m.y + self.scroll_y / self.line_h * MINI_LINE - self.mini_scroll();
        (top, self.bounds.h / self.line_h * MINI_LINE)
    }

    /// Scroll so the slider, grabbed `mini_grab` below its top, sits under
    /// the mouse at `y`. The slider moves `k` px per px of scroll (both
    /// its place and the minimap's scroll are linear in it).
    fn drag_mini(&mut self, y: f32) {
        let Some(grab) = self.mini_grab else {
            return;
        };
        let max = self.max_scroll_y();
        if max <= 0.0 {
            return;
        }
        let extra = (self.row_count() as f32 * MINI_LINE - self.bounds.h).max(0.0);
        let k = MINI_LINE / self.line_h - extra / max;
        if k <= 0.0 {
            return;
        }
        let top = y - grab - self.minimap_rect().y;
        self.momentum.velocity = 0.0;
        self.scroll_y = self.snap((top / k).clamp(0.0, max));
    }

    /// A line's minimap blocks from its text and styles: runs of
    /// non-blank characters of one colour.
    fn mini_runs_of(text: &str, spans: &[(Range<usize>, SpanStyle)]) -> MiniRuns {
        let mut runs: Vec<(u16, u16, Color)> = Vec::new();
        let mut col = 0u16;
        for (byte, c) in text.char_indices() {
            if c == '\n' {
                break;
            }
            let width = if c == '\t' { 4 } else { 1 };
            if !c.is_whitespace() {
                let color = spans
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(&byte))
                    .map_or(theme::CODE.get(), |(_, st)| st.color);
                match runs.last_mut() {
                    Some((start, n, last)) if *last == color && *start + *n == col => *n += 1,
                    _ => runs.push((col, 1, color)),
                }
            }
            col = col.saturating_add(width);
        }
        std::rc::Rc::new(runs)
    }

    /// Paint the minimap: each line's blocks, then the slider.
    /// One row of a rendered doc comment (D-215) at `x`, `y`: prose in the
    /// UI font, code on its background, a rule; its links' boxes kept for
    /// clicks.
    fn draw_doc_row(&mut self, cx: &mut DrawCx, r: &DocRow, x: f32, y: f32, clip: Rect) {
        let s = cx.scale;
        let x = x + r.indent as f32 * self.char_w;
        cx.scene.push_clip(clip);
        match r.kind {
            DocRowKind::Blank => {}
            DocRowKind::Rule => {
                let w = (clip.x + clip.w - x - 16.0)
                    .max(0.0)
                    .min(60.0 * self.char_w);
                cx.scene.quad(Quad::fill(
                    Rect::new(x, ((y + self.line_h / 2.0) * s).round() / s, w, 1.0),
                    theme::BORDER.get(),
                ));
            }
            DocRowKind::Text | DocRowKind::Code => {
                let spans: Vec<(Range<usize>, SpanStyle)> = r
                    .spans
                    .iter()
                    .map(|(range, st)| {
                        let mut st = *st;
                        if st.color == POPUP_PROSE.get() {
                            st.color = DOC_TEXT.get();
                        }
                        (range.clone(), st)
                    })
                    .collect();
                let shaped =
                    cx.text
                        .shape_line_styled(&r.text, &spans, DOC_TEXT.get(), &self.style, s);
                if r.kind == DocRowKind::Code {
                    cx.scene.quad(Quad::fill(
                        Rect::new(x - 4.0, y, shaped.width / s + 8.0, self.line_h),
                        DOC_CODE_BG.get(),
                    ));
                }
                cx.text.paint_line(cx.scene, &shaped, (x, y));
                for (range, url) in &r.links {
                    let x0 = x + shaped.x_for_byte(range.start) / s;
                    let x1 = x + shaped.x_for_byte(range.end) / s;
                    self.doc_link_boxes
                        .push((Rect::new(x0, y, x1 - x0, self.line_h), url.clone()));
                }
            }
        }
        cx.scene.pop_clip();
    }

    fn draw_minimap(&mut self, cx: &mut DrawCx) {
        let m = self.minimap_rect();
        // Not being repainted (a caret's row is): nothing to work out
        // (its lines' text and hashes, 240 lines a time; D-366).
        if !cx.scene.shows(m) {
            return;
        }
        cx.scene.quad(Quad::fill(m, theme::BG.get()));
        // A hairline on its left, the colour that separates the editor
        // from its tabs (D-149).
        cx.scene.quad(Quad::fill(
            Rect::new(m.x, m.y, 1.0, m.h),
            theme::SHELL.get(),
        ));
        let scroll = self.mini_scroll();
        // By rows, as the text shows (folded lines left out, D-212).
        let first = (scroll / MINI_LINE) as usize;
        let last = (((scroll + m.h) / MINI_LINE).ceil() as usize).min(self.row_count());
        let max_cols = ((m.w - 2.0 * MINI_INSET) / MINI_CHAR) as u16;
        // Lines whose text hasn't been seen with these styles: pull their
        // styles in contiguous batches.
        // Each line's text is read and hashed once per version of the
        // text, not on every repaint (a scroll repaints it every frame;
        // D-366): later only for lines whose runs aren't there.
        let version = self.buffer.version();
        if self.mini_hashes.0 != version || self.mini_hashes.1.len() > 50_000 {
            self.mini_hashes = (version, HashMap::new());
        }
        let texts: Vec<(usize, Option<String>, u64)> = (first..last)
            .map(|row| {
                let l = self.line_of_row(row);
                if let Some(&h) = self.mini_hashes.1.get(&l) {
                    return (l, None, h);
                }
                let t = self.buffer.line(l);
                let h = hash(&t);
                self.mini_hashes.1.insert(l, h);
                (l, Some(t), h)
            })
            .collect();
        let text_of = |me: &Self, k: usize| -> String {
            let (l, t, _): &(usize, Option<String>, u64) = &texts[k];
            t.clone().unwrap_or_else(|| me.buffer.line(*l))
        };
        // New lines now; lines whose styles changed a few at a time, so a
        // parse landing doesn't re-highlight the whole minimap in one frame
        // (2-7 ms for 240 lines of a big file).
        let generation = self.mini_generation;
        let mut budget = MINI_RESTYLE_ROWS;
        let mut stale_left = false;
        let want: Vec<bool> = texts
            .iter()
            .map(|(_, _, h)| match self.mini_runs.get(h) {
                None => true,
                Some((g, _)) if *g != generation => {
                    let now = budget > 0;
                    budget = budget.saturating_sub(1);
                    stale_left |= !now;
                    now
                }
                Some(_) => false,
            })
            .collect();
        if stale_left {
            cx.set_needs_display_in_at(m, Instant::now() + MINI_RESTYLE_EVERY);
        }
        let mut i = 0;
        while i < texts.len() {
            if !want[i] {
                i += 1;
                continue;
            }
            // A run of consecutive lines (a fold breaks it).
            let mut j = i + 1;
            while j < texts.len() && want[j] && texts[j].0 == texts[j - 1].0 + 1 {
                j += 1;
            }
            let (a, b) = (texts[i].0, texts[j - 1].0 + 1);
            let styles = match &self.styles {
                // Lines the styles leave plain: the highlighter's (S25: a
                // language highlighted without a grammar).
                Some(st) => {
                    let rows = st.line_styles(&self.buffer.rope(), a..b);
                    self.with_highlighter(rows, a)
                }
                None => (i..j)
                    .map(|k| {
                        (self.highlight)(&text_of(self, k))
                            .into_iter()
                            .map(|(r, c)| (r, SpanStyle::from(c)))
                            .collect()
                    })
                    .collect(),
            };
            for (k, spans) in styles.into_iter().enumerate() {
                let h = texts[i + k].2;
                let t = text_of(self, i + k);
                self.mini_runs
                    .insert(h, (generation, Self::mini_runs_of(&t, &spans)));
            }
            i = j;
        }
        if self.mini_runs.len() > 8192 {
            let keep: std::collections::HashSet<u64> = texts.iter().map(|t| t.2).collect();
            self.mini_runs.retain(|h, _| keep.contains(h));
        }
        let s = cx.scale;
        let block_h = (MINI_LINE * s - 1.0).max(1.0) / s;
        for (k, (_, _, h)) in texts.iter().enumerate() {
            let y = m.y + (first + k) as f32 * MINI_LINE - scroll;
            let Some((_, runs)) = self.mini_runs.get(h) else {
                continue;
            };
            for &(col, n, color) in runs.iter() {
                if col >= max_cols {
                    break;
                }
                let n = n.min(max_cols - col);
                let x = m.x + MINI_INSET + col as f32 * MINI_CHAR;
                cx.scene.quad(Quad::fill(
                    Rect::new(x, y, n as f32 * MINI_CHAR, block_h),
                    color.with_alpha(0.65),
                ));
            }
        }
        let (top, h) = self.mini_slider();
        let color = if self.mini_hover || self.mini_grab.is_some() {
            MINI_SLIDER_HOVER
        } else {
            MINI_SLIDER
        };
        cx.scene.quad(Quad::fill(
            Rect::new(m.x, top, m.w, h).intersect(&m),
            color.get(),
        ));
    }

    /// The lens for the mouse at window y `y` over the scrollbar (S23):
    /// the line there and the lens's rect, left of the bar (and the
    /// minimap), centred on
    /// the mouse within the editor.
    fn lens_at(&self, y: f32) -> Option<(usize, Rect)> {
        let track = self.track_rect();
        let n = self.buffer.line_count();
        if track.h <= 0.0 || n == 0 {
            return None;
        }
        let line = (((y - track.y) / track.h) * n as f32)
            .floor()
            .clamp(0.0, (n - 1) as f32) as usize;
        let h = LENS_LINES as f32 * self.line_h + 10.0;
        let text = self.text_rect();
        let w = (text.w * 0.6).clamp(200.0, 640.0).min(text.w - 8.0);
        if w < 120.0 || h > self.bounds.h {
            return None;
        }
        let top = (y - h / 2.0).clamp(self.bounds.y, self.bounds.y + self.bounds.h - h);
        // Against the text's right edge: left of the minimap, if any.
        let right = (text.x + text.w).min(track.x);
        Some((
            line,
            Rect::new((right - w - 6.0).round(), top.round(), w.round(), h.round()),
        ))
    }

    /// Show the lens (or none), repainting where it was and where it is.
    fn set_lens(&mut self, cx: &mut EventCx, lens: Option<(usize, Rect)>) {
        if lens == self.lens {
            return;
        }
        if let Some((_, r)) = self.lens {
            cx.set_needs_display_in(r);
        }
        self.lens = lens;
        if let Some((_, r)) = self.lens {
            cx.set_needs_display_in(r);
        }
    }

    /// The lens: the lines around its line, numbered, in their colours;
    /// its line marked.
    fn draw_lens(&mut self, cx: &mut DrawCx) {
        let Some((line, r)) = self.lens else {
            return;
        };
        let s = cx.scale;
        cx.scene.push_layer();
        cx.scene.quad(
            Quad::fill(r, theme::BG.get())
                .rounded(6.0)
                .border(1.0, theme::MENU_BORDER.get()),
        );
        cx.scene
            .push_clip(Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0));
        let n = self.buffer.line_count();
        let first = line
            .saturating_sub(LENS_LINES / 2)
            .min(n.saturating_sub(LENS_LINES));
        let numbers = self.number_style();
        let num_w = ((n.max(1) as f32).log10().floor() + 1.0) * self.char_w + 16.0;
        for k in 0..LENS_LINES {
            let l = first + k;
            if l >= n {
                break;
            }
            let y = r.y + 5.0 + k as f32 * self.line_h;
            if l == line {
                cx.scene.quad(Quad::fill(
                    Rect::new(r.x + 1.0, y, r.w - 2.0, self.line_h),
                    theme::CURRENT_LINE.get(),
                ));
            }
            let num = cx.text.shape_line(
                &(l + 1).to_string(),
                &[],
                theme::LINE_NUMBER.get(),
                &numbers,
                s,
            );
            let ny = ((y + (self.line_h - num.height / s) / 2.0) * s).round() / s;
            let nx = ((r.x + num_w - 8.0 - num.width / s) * s).round() / s;
            cx.text.paint_line(cx.scene, &num, (nx, ny));
            let disp = self.display(l);
            let shaped = self.shaped(cx, l, &disp);
            let ty = ((y + (self.line_h - shaped.height / s) / 2.0) * s).round() / s;
            cx.text
                .paint_line(cx.scene, &shaped, (((r.x + num_w) * s).round() / s, ty));
        }
        cx.scene.pop_clip();
    }

    fn track_rect(&self) -> Rect {
        let b = self.bounds;
        Rect::new(b.x + b.w - self.track_w(), b.y, self.track_w(), b.h)
    }

    fn state(&self) -> ViewState {
        let line = |c| self.buffer.char_to_line_col(c).0;
        let sel = self.buffer.sel.range();
        ViewState {
            version: self.buffer.version(),
            line_count: self.buffer.line_count(),
            caret_line: line(self.buffer.caret()),
            sel_lines: (!sel.is_empty()).then(|| (line(sel.start), line(sel.end))),
            caret: self.buffer.caret(),
            sel: (sel.start, sel.end),
            scroll: (self.scroll_x, self.scroll_y),
            preedit: self.preedit.clone(),
            hover: self.hover,
            link: self.link.clone(),
            stops: self.snippet_stops(),
            h_bar: self.h_bar_row(),
            virtual_col: self.buffer.virtual_col(),
            rows: self.row_count(),
            tables: self
                .tables()
                .map(|l| l.signature.clone())
                .unwrap_or_default(),
            extra: if self.buffer.has_extra_carets() {
                self.buffer
                    .selections()
                    .iter()
                    .skip(1)
                    .map(|s| {
                        let r = s.range();
                        ((s.anchor, s.head), (line(r.start), line(r.end)))
                    })
                    .collect()
            } else {
                Vec::new()
            },
        }
    }

    /// The snippet's fields where they occur (chars), each with whether
    /// it's the current one; not the end.
    fn snippet_stops(&self) -> Vec<(Range<usize>, bool)> {
        let Some(s) = &self.snippet else {
            return Vec::new();
        };
        let current = s.stops.get(s.at).copied();
        s.fields
            .iter()
            .enumerate()
            .flat_map(|(i, f)| {
                f.markers
                    .iter()
                    .enumerate()
                    .map(move |(k, &m)| (m, k == 0 && current == Some(i)))
            })
            .filter_map(|(m, cur)| Some((self.buffer.marker(m)?, cur)))
            .collect()
    }

    /// Whether a snippet or live template is being filled in.
    pub fn in_template(&self) -> bool {
        self.snippet.is_some()
    }

    /// The live template's fields' values, by name (tests, D-627).
    pub fn template_values(&self) -> Vec<(String, String)> {
        let Some(s) = &self.snippet else {
            return Vec::new();
        };
        s.fields
            .iter()
            .map(|f| (f.name.clone(), self.marker_text(f.markers[0])))
            .collect()
    }

    fn marker_text(&self, m: usize) -> String {
        self.buffer
            .marker(m)
            .map(|r| {
                let len = self.buffer.len_chars();
                self.buffer
                    .rope()
                    .slice(r.start.min(len)..r.end.min(len))
                    .to_string()
            })
            .unwrap_or_default()
    }

    /// Reaching a `complete()` field asked for completion: once.
    /// The choices of the live template field just reached (`enum(…)`,
    /// D-644), once.
    pub fn take_wants_choices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wants_choices)
    }

    /// Put `text` in the live template field the caret is at (a choice
    /// from its list, D-644), selected as typed in, its other occurrences
    /// and the fields computed from it following. Returns the rects to
    /// repaint.
    pub fn choose_in_field(&mut self, text: &str) -> Vec<Rect> {
        let Some(s) = &self.snippet else {
            return Vec::new();
        };
        let Some(r) = self.buffer.marker(s.stop_marker(s.at)) else {
            return Vec::new();
        };
        self.buffer.set_caret(r.start, false);
        self.buffer.set_caret(r.end, true);
        self.buffer.insert(text);
        self.check_snippet();
        vec![self.bounds]
    }

    /// Space after a live template's abbreviation (D-643): held back for
    /// the owner to expand.
    fn holds_space(&mut self, t: &str) -> bool {
        let hold = t == " "
            && self.buffer.sel.is_empty()
            && !self.buffer.has_extra_carets()
            && self.snippet.is_none()
            && SPACE_EXPANDS.with(|s| {
                s.borrow().as_ref().is_some_and(|f| {
                    let caret = self.buffer.caret();
                    let (line, col) = self.buffer.char_to_line_col(caret);
                    let before: String = self.buffer.line(line).chars().take(col).collect();
                    f(&before)
                })
            });
        if hold {
            self.space_expansion = true;
        }
        hold
    }

    /// Whether Space was held back for a live template since the last
    /// call (D-643); the owner expands it, else types the space.
    pub fn take_space_expansion(&mut self) -> bool {
        std::mem::take(&mut self.space_expansion)
    }

    pub fn take_wants_completion(&mut self) -> bool {
        std::mem::take(&mut self.wants_completion)
    }

    /// Insert a live template (D-627) over `range` (chars) as one undo
    /// step and start filling it in: Tab and ⇧Tab (and Enter) go through
    /// its stops, a field's other occurrences follow what's typed in it,
    /// and fields computed from others follow them until typed in. With
    /// no stops, the caret goes to its end. Returns the rects to repaint.
    pub fn insert_template(&mut self, range: Range<usize>, t: snippet::TemplateText) -> Vec<Rect> {
        self.end_snippet();
        self.buffer.clear_extra_carets();
        let at = range.start;
        self.buffer
            .apply_edits(vec![(range, t.text.clone())], at + t.end);
        let fields: Vec<SessionField> = t
            .fields
            .iter()
            .map(|f| SessionField {
                markers: f
                    .ranges
                    .iter()
                    .map(|r| self.buffer.add_marker(at + r.start..at + r.end))
                    .collect(),
                name: f.name.clone(),
                complete: f.complete,
                choices: f.choices.clone(),
                compute: f.compute.clone(),
                fixed: false,
            })
            .filter(|f| !f.markers.is_empty())
            .collect();
        let stops: Vec<usize> = t
            .fields
            .iter()
            .filter(|f| !f.ranges.is_empty())
            .enumerate()
            .filter(|(_, f)| f.stop)
            .map(|(i, _)| i)
            .collect();
        if stops.is_empty() {
            for f in &fields {
                for &m in &f.markers {
                    self.buffer.remove_marker(m);
                }
            }
            self.buffer.set_caret(at + t.end, false);
        } else {
            let end = self.buffer.add_marker(at + t.end..at + t.end);
            self.snippet = Some(Session {
                fields,
                stops,
                end,
                at: 0,
                template: true,
                synced: self.buffer.version(),
            });
            self.select_stop(0);
        }
        self.reveal_caret();
        vec![self.bounds]
    }

    /// Apply a completion (D-083): `text` replaces `range` (chars),
    /// expanded as an LSP snippet if `snippet`; `others` (chars, in the
    /// text before; e.g. an import) go in with it as one undo step. A
    /// snippet with tab stops starts a session: Tab and ⇧Tab move between
    /// them. Returns the rects to repaint.
    pub fn apply_completion(
        &mut self,
        range: Range<usize>,
        text: &str,
        snippet: bool,
        others: Vec<(Range<usize>, String)>,
    ) -> Vec<Rect> {
        let scroll = (self.scroll_x, self.scroll_y);
        let lines = self.buffer.line_count();
        let first = others
            .iter()
            .map(|(r, _)| r.start)
            .chain([range.start])
            .min()
            .unwrap_or(range.start);
        let (first_line, _) = self.buffer.char_to_line_col(first);
        let before = self.snippet_stops();
        // The selection and caret line now: they go away.
        let sel = self.buffer.sel.range();
        let old_rows =
            self.buffer.char_to_line_col(sel.start).0..=self.buffer.char_to_line_col(sel.end).0;
        let expanded = if snippet {
            snippet::expand(text)
        } else {
            let n = text.chars().count();
            snippet::Expanded {
                text: text.to_string(),
                stops: std::iter::once(n..n).collect(),
            }
        };
        // Its later lines indented as the line it goes on (LSP's
        // adjustIndentation, which servers' multi-line items expect;
        // D-599).
        let indent: String = {
            let line = self.buffer.char_to_line_col(range.start).0;
            self.buffer
                .line(line)
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect()
        };
        let expanded = snippet::indent_lines(expanded, &indent);
        self.end_snippet();
        // Every other caret gets it too (D-213): where the same prefix was
        // typed before it, in place of that prefix; the snippet's tab stops
        // stay with the primary, the others end after its final stop.
        let caret = self.buffer.caret();
        let (before_len, after_len) = (
            caret.saturating_sub(range.start),
            range.end.saturating_sub(caret),
        );
        let prefix: String = {
            let rope = self.buffer.rope();
            rope.slice(range.start.min(caret)..caret).to_string()
        };
        let len = self.buffer.len_chars();
        // (marker, whether it was completed): every other caret is kept.
        let mut also: Vec<(usize, bool)> = Vec::new();
        let mut edits = others;
        for s in self.buffer.selections().into_iter().skip(1) {
            let at = s.head.min(len);
            let r = at.saturating_sub(before_len)..(at + after_len).min(len);
            let same = s.is_empty()
                && at >= before_len
                && self.buffer.rope().slice(r.start..at) == prefix.as_str();
            if same {
                also.push((self.buffer.add_marker(r.clone()), true));
                edits.push((r, expanded.text.clone()));
            } else {
                also.push((self.buffer.add_marker(at..at), false));
            }
        }
        let main = self.buffer.add_marker(range.clone());
        edits.push((range, expanded.text.clone()));
        self.buffer.apply_edits(edits, 0);
        let last_stop = expanded.stops.last().map_or(0, |r| r.end);
        let extra_carets: Vec<usize> = also
            .iter()
            .filter_map(|&(m, done)| {
                let r = self.buffer.marker(m)?;
                self.buffer.remove_marker(m);
                Some(if done { r.start + last_stop } else { r.end })
            })
            .collect();
        let at = self.buffer.marker(main).map_or(0, |m| m.start);
        self.buffer.remove_marker(main);
        let ids: Vec<usize> = expanded
            .stops
            .iter()
            .map(|r| self.buffer.add_marker(at + r.start..at + r.end))
            .collect();
        if ids.len() > 1 {
            let (end, fields) = ids.split_last().unwrap();
            self.snippet = Some(Session {
                stops: (0..fields.len()).collect(),
                fields: fields
                    .iter()
                    .map(|&m| SessionField {
                        markers: vec![m],
                        name: String::new(),
                        complete: false,
                        choices: Vec::new(),
                        compute: None,
                        fixed: true,
                    })
                    .collect(),
                end: *end,
                at: 0,
                template: false,
                synced: self.buffer.version(),
            });
            self.select_stop(0);
        } else {
            let end = at + expanded.stops[0].end;
            self.buffer.set_caret(end, false);
        }
        if !extra_carets.is_empty() {
            self.buffer.add_carets(extra_carets);
            // Their rows repaint too.
            self.reveal_caret();
            return vec![self.bounds];
        }
        self.reveal_caret();
        if (self.scroll_x, self.scroll_y) != scroll || self.buffer.line_count() != lines {
            return vec![self.bounds];
        }
        let (last_line, _) = self.buffer.char_to_line_col(self.buffer.caret());
        let mut rects: Vec<Rect> = (first_line..=last_line.max(first_line))
            .chain(old_rows)
            .map(|l| self.row_rect(l))
            .collect();
        for (r, _) in &before {
            rects.push(
                self.row_rect(
                    self.buffer
                        .char_to_line_col(r.start.min(self.buffer.len_chars()))
                        .0,
                ),
            );
        }
        rects
    }

    /// Apply edits (chars, in the current text; e.g. an import that
    /// arrived after a completion) as one undo step, the caret staying put
    /// relative to the text around it. Returns the rects to repaint.
    pub fn apply_edits_keeping_caret(&mut self, edits: Vec<(Range<usize>, String)>) -> Vec<Rect> {
        let caret = self
            .buffer
            .add_marker(self.buffer.caret()..self.buffer.caret());
        self.buffer.apply_edits(edits, 0);
        let at = self.buffer.marker(caret).map_or(0, |m| m.end);
        self.buffer.remove_marker(caret);
        self.buffer.set_caret(at, false);
        // Rows moved, so everything repaints.
        vec![self.bounds]
    }

    /// A live template's reformatting (D-645): `edits` applied with the
    /// selection (the field being filled in) and the session kept, their
    /// change not taken for typing. Returns the rects to repaint.
    pub fn apply_template_format(&mut self, edits: Vec<(Range<usize>, String)>) -> Vec<Rect> {
        let sel = self.buffer.sel.range();
        let head_first = self.buffer.caret() == sel.start;
        let m = self.buffer.add_marker(sel);
        self.buffer.apply_edits_joined(edits);
        if let Some(r) = self.buffer.marker(m) {
            if head_first {
                self.buffer.set_caret(r.end, false);
                self.buffer.set_caret(r.start, true);
            } else {
                self.buffer.set_caret(r.start, false);
                self.buffer.set_caret(r.end, true);
            }
        }
        self.buffer.remove_marker(m);
        let version = self.buffer.version();
        if let Some(s) = &mut self.snippet {
            s.synced = version;
        }
        vec![self.bounds]
    }

    /// Select stop `i` of the snippet session (`stops.len()`: its end,
    /// which ends it).
    fn select_stop(&mut self, i: usize) {
        let Some(s) = &mut self.snippet else {
            return;
        };
        let i = i.min(s.stops.len());
        s.at = i;
        let m = s.stop_marker(i);
        let complete = s.stops.get(i).is_some_and(|&f| s.fields[f].complete);
        let choices = s
            .stops
            .get(i)
            .map(|&f| s.fields[f].choices.clone())
            .unwrap_or_default();
        let last = i == s.stops.len();
        if let Some(r) = self.buffer.marker(m) {
            self.buffer.set_caret(r.start, false);
            // The end is a place, however typing next to it grew it.
            if !last {
                self.buffer.set_caret(r.end, true);
            }
        }
        if complete {
            self.wants_completion = true;
        }
        self.wants_choices = choices;
        if last {
            self.end_snippet();
        }
    }

    fn end_snippet(&mut self) {
        // Its own markers only: inlay hints hold markers too.
        if let Some(s) = self.snippet.take() {
            for f in s.fields {
                for m in f.markers {
                    self.buffer.remove_marker(m);
                }
            }
            self.buffer.remove_marker(s.end);
        }
    }

    /// End the session if the caret left the current stop; else bring
    /// the fields in line with what was typed (D-627): the current one's
    /// other occurrences, and the fields computed from others.
    fn check_snippet(&mut self) {
        let Some(s) = &self.snippet else {
            return;
        };
        let inside = self
            .buffer
            .marker(s.stop_marker(s.at))
            .is_some_and(|r| (r.start..=r.end).contains(&self.buffer.caret()));
        if !inside {
            self.end_snippet();
            return;
        }
        let version = self.buffer.version();
        if s.synced == version || !s.template {
            return;
        }
        let current = s.stops.get(s.at).copied();
        let values: HashMap<String, String> = s
            .fields
            .iter()
            .map(|f| (f.name.clone(), self.marker_text(f.markers[0])))
            .collect();
        let lookup = |n: &str| values.get(n).cloned();
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut fixed = None;
        for (i, f) in s.fields.iter().enumerate() {
            let value = if Some(i) == current {
                fixed = Some(i);
                values.get(&f.name).cloned().unwrap_or_default()
            } else if let (false, Some(c)) = (f.fixed, &f.compute) {
                match c(&lookup) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                continue;
            };
            let skip = usize::from(Some(i) == current);
            for &m in f.markers.iter().skip(skip) {
                if self.marker_text(m) != value
                    && let Some(r) = self.buffer.marker(m)
                {
                    edits.push((r, value.clone()));
                }
            }
        }
        if let Some(s) = &mut self.snippet
            && let Some(i) = fixed
        {
            s.fields[i].fixed = true;
        }
        if !edits.is_empty() {
            self.buffer.apply_edits_joined(edits);
        }
        let version = self.buffer.version();
        if let Some(s) = &mut self.snippet {
            s.synced = version;
        }
    }

    /// The ⌘-hover link: (line, byte columns).
    pub fn link(&self) -> Option<(usize, Range<usize>)> {
        self.link.clone()
    }

    /// The word (letters, digits, `_`) at char `at`, as chars.
    fn word_at(&self, at: usize) -> Option<Range<usize>> {
        let rope = self.buffer.rope();
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        if at >= rope.len_chars() || !is_word(rope.char(at)) {
            return None;
        }
        let mut a = at;
        while a > 0 && is_word(rope.char(a - 1)) {
            a -= 1;
        }
        let mut b = at;
        while b < rope.len_chars() && is_word(rope.char(b)) {
            b += 1;
        }
        Some(a..b)
    }

    /// The word under the mouse while ⌘ is held: (line, byte columns,
    /// chars).
    fn link_at(&self, pos: (f32, f32), scale: f32) -> Option<(usize, Range<usize>, Range<usize>)> {
        if pos.0 < self.text_x() {
            return None;
        }
        let at = self.hit(pos.0, pos.1, scale);
        let w = self.word_at(at)?;
        let (line, a) = self.buffer.char_to_line_col(w.start);
        let (_, b) = self.buffer.char_to_line_col(w.end);
        Some((
            line,
            self.buffer.line_col_to_byte(line, a)..self.buffer.line_col_to_byte(line, b),
            w,
        ))
    }

    /// The mouse has rested on a word for [`HOVER_DELAY`]: a char of it
    /// to ask for docs, once per rest. Not while a button is held, over a
    /// problem (it has its own tooltip), or once the mouse has left the
    /// editor: a word crossed on the way into a popup mustn't replace it
    /// (D-128).
    pub fn hover_request(&mut self, now: Instant) -> Option<usize> {
        let (word, since) = self.hover_word.clone()?;
        let delay = self.hover_delay?;
        if now.duration_since(since) < delay
            || self.dragging
            || self.hover.is_some()
            || self.mouse.is_none()
        {
            return None;
        }
        if self.hover_asked == Some(word.start) {
            return None;
        }
        self.hover_asked = Some(word.start);
        Some(word.start)
    }

    /// The word under the mouse (chars), if any. Kept when the mouse
    /// leaves the editor (e.g. into a popup about that word).
    pub fn hovered_word(&self) -> Option<Range<usize>> {
        self.hover_word.as_ref().map(|(w, _)| w.clone())
    }

    /// A ⌘-hovered word waiting to be confirmed as a link: a char in it
    /// (ask whether it resolves there).
    pub fn link_probe(&self) -> Option<usize> {
        let (line, bytes, chars) = self.link_candidate.as_ref()?;
        if self.link.as_ref() == Some(&(*line, bytes.clone())) {
            return None;
        }
        Some(chars.start)
    }

    /// The word at char `at` resolves: underline it if it's still the one
    /// under the mouse. Returns the row to repaint.
    pub fn confirm_link(&mut self, at: usize) -> Option<Rect> {
        let (line, bytes, chars) = self.link_candidate.clone()?;
        if !chars.contains(&at) {
            return None;
        }
        self.link = Some((line, bytes));
        Some(self.row_rect(line))
    }

    /// Scrolling: move the already-drawn pixels instead of repainting
    /// (`scrollRect:by:`). Vertical scroll moves gutter and text together;
    /// horizontal scroll moves only the text. The track's thumb moved, so
    /// the track repaints.
    fn scroll_damage(&mut self, cx: &mut EventCx, before: (f32, f32)) {
        let (dsx, dsy) = (self.scroll_x - before.0, self.scroll_y - before.1);
        // Sticky headers are fixed (D-141): repaint them as they were and
        // will be, and wherever the blit lays their old pixels. Sideways
        // they scroll with the text, so only their shadow's blurred end
        // repaints (the whole area would merge with the full-height strip
        // the blit uncovers: everything repainted, D-187).
        if dsy == 0.0 && dsx != 0.0 {
            let t = self.text_rect();
            for a in [
                self.sticky_area(&self.sticky_drawn),
                self.sticky_area(&self.sticky()),
            ]
            .into_iter()
            .flatten()
            {
                let end = 12.0f32.min(a.w);
                cx.set_needs_display_in(Rect::new(t.x + t.w - end, a.y, end, a.h));
            }
        } else if dsx != 0.0 || dsy != 0.0 {
            let c = self.content_rect();
            let now = self.sticky();
            for a in [self.sticky_area(&self.sticky_drawn), self.sticky_area(&now)]
                .into_iter()
                .flatten()
            {
                cx.set_needs_display_in(a);
                let moved = Rect::new(a.x, a.y - dsy, a.w, a.h).intersect(&c);
                if moved.w > 0.0 && moved.h > 0.0 {
                    cx.set_needs_display_in(moved);
                }
            }
        }
        // The problems widget and a stripe mark's message are fixed too
        // (D-590): repainted where they are and where a blit lays them.
        if dsx != 0.0 || dsy != 0.0 {
            let c = self.content_rect();
            for a in self.fixed_rects() {
                cx.set_needs_display_in(a);
                for moved in [
                    Rect::new(a.x, a.y - dsy, a.w, a.h),
                    Rect::new(a.x - dsx, a.y, a.w, a.h),
                ] {
                    let moved = moved.intersect(&c);
                    if moved.w > 0.0 && moved.h > 0.0 {
                        cx.set_needs_display_in(moved);
                    }
                }
            }
        }
        if dsy != 0.0 {
            cx.scroll_rect(self.above_h_bar(self.content_rect()), 0.0, -dsy);
        }
        if dsx != 0.0 {
            cx.scroll_rect(self.above_h_bar(self.text_rect()), -dsx, 0.0);
        }
        // Sideways: the horizontal bar shows for a while (D-192), once
        // the blits above (made as it was) are done.
        if dsx != 0.0 {
            self.bars.wake_h();
        }
        if dsx != 0.0 || dsy != 0.0 {
            cx.set_needs_display_in(self.track_rect());
            if let Some(bar) = self.h_bar_row() {
                cx.set_needs_display_in(bar);
            }
        }
        if dsy != 0.0 && self.minimap {
            cx.set_needs_display_in(self.minimap_rect());
        }
    }

    /// Invalidate exactly what changed between `before` and now.
    fn invalidate_changes(&mut self, cx: &mut EventCx, before: &ViewState, edited_line: usize) {
        // The widest line got narrower (an undo, a deletion): scrolling
        // stops sooner, so it moves back now, where its damage is worked
        // out, not when it's next drawn.
        if self.scroll_x > self.max_scroll_x() {
            self.scroll_x = self.snap(self.max_scroll_x());
        }
        self.hover = self.hover_now();
        let after = self.state();
        if after == before.clone() {
            return;
        }
        // Text changes can change the sticky headers (D-141).
        let now = self.sticky();
        if now != self.sticky_drawn {
            for a in [self.sticky_area(&self.sticky_drawn), self.sticky_area(&now)]
                .into_iter()
                .flatten()
            {
                cx.set_needs_display_in(a);
            }
        }
        // The lines the text changed on (in the new text): an undo or a
        // fix may change text far from the caret.
        let dirty = self.buffer.take_dirty().map(|r| {
            let len = self.buffer.len_chars();
            let line = |c: usize| self.buffer.char_to_line_col(c.min(len)).0;
            line(r.start)..=line(r.end)
        });
        let digits = |n: usize| n.to_string().len().max(3);
        if digits(after.line_count) != digits(before.line_count) {
            // The gutter changed width: everything moved.
            cx.set_needs_display();
            return;
        }
        let delta = after.line_count as isize - before.line_count as isize;
        // A table laid out again (D-1092): its rows and the markers' row
        // over it.
        let mut table_from = usize::MAX;
        if after.tables != before.tables {
            let (old, new) = (&before.tables, &after.tables);
            for &(first, n, _) in old
                .iter()
                .filter(|t| !new.contains(t))
                .chain(new.iter().filter(|t| !old.contains(t)))
            {
                table_from = table_from.min(first);
                let top = self.row_rect(first.min(after.line_count.saturating_sub(1)));
                let last = (first + n).min(after.line_count).saturating_sub(1);
                let bottom = self.row_rect(last);
                let y = top.y - self.line_h;
                cx.set_needs_display_in(Rect::new(
                    top.x,
                    y,
                    top.w,
                    (bottom.y + bottom.h - y).max(0.0),
                ));
            }
        }
        // A line now takes more or fewer rows (soft wrap, a table's
        // markers): the rows below move (D-217).
        let row_delta = after.rows as isize - before.rows as isize;
        if row_delta != delta {
            let from = edited_line.min(after.caret_line).min(table_from);
            cx.set_needs_display_in(self.rows_from(from));
            cx.set_needs_display_in(self.track_rect());
        }
        if delta != 0 {
            let changed = dirty
                .as_ref()
                .map_or(usize::MAX, |d| *d.start())
                .min(before.caret_line)
                .min(after.caret_line);
            let first_shift = changed + 1;
            // Squiggles below the edit move with their text, like
            // IntelliJ's range markers, until fresh analysis arrives.
            for d in self
                .diagnostics
                .iter_mut()
                .chain(&mut self.all_diagnostics)
                .chain(&mut self.server_diagnostics)
                .chain(&mut self.extra_diagnostics)
            {
                if d.line >= first_shift {
                    d.line = (d.line as isize + delta).max(0) as usize;
                }
            }
            // And breakpoints (D-167) and bookmarks (D-251), for good. The
            // gutter doesn't move with the text (no blit), so each moved
            // mark's cell repaints where it was and where it is (D-251).
            let mut cells: Vec<usize> = Vec::new();
            for m in &mut self.breakpoints {
                if m.line >= first_shift {
                    cells.push(m.line);
                    m.line = (m.line as isize + delta).max(0) as usize;
                    cells.push(m.line);
                }
            }
            for (l, _) in &mut self.bookmarks {
                if *l >= first_shift {
                    cells.push(*l);
                    *l = (*l as isize + delta).max(0) as usize;
                    cells.push(*l);
                }
            }
            self.bookmarks.dedup_by_key(|b| b.0);
            cells.sort_unstable();
            cells.dedup();
            let g = self.gutter_width();
            for l in cells {
                let r = self.row_rect(l);
                cx.set_needs_display_in(Rect::new(r.x, r.y, g, r.h));
            }
            // So do change markers, until the next diff (D-152).
            for c in &mut self.changes {
                if c.lines.start >= first_shift {
                    let s = (c.lines.start as isize + delta).max(0) as usize;
                    c.lines = s..s + c.lines.len();
                }
            }
            // Syntax spans move with their lines too, so shifted rows keep
            // matching and the blit below stays valid.
            let shifted: HashMap<usize, Vec<(Range<usize>, SpanStyle)>> = self
                .line_spans
                .drain()
                .filter_map(|(l, sp)| {
                    if l < first_shift {
                        Some((l, sp))
                    } else {
                        let to = l as isize + delta;
                        (to >= first_shift as isize).then_some((to as usize, sp))
                    }
                })
                .collect();
            self.line_spans = shifted;
            // Near the caret, and the change is there too.
            let near = before.caret_line.abs_diff(after.caret_line) <= 1
                && changed >= before.caret_line.min(after.caret_line);
            // (One caret only: several edit in several places.)
            let single = before.extra.is_empty() && after.extra.is_empty();
            if delta.abs() == 1
                && row_delta == delta
                && near
                && single
                && after.scroll == before.scroll
            {
                // One line inserted or removed: move the text below it
                // (not the gutter: line numbers stay put).
                let below = self.rows_from(first_shift).intersect(&self.text_rect());
                cx.scroll_rect(self.above_h_bar(below), 0.0, delta as f32 * self.line_h);
                // Fixed things the blit moved (D-590): where they are, and
                // where their pixels went.
                for a in self.fixed_rects() {
                    cx.set_needs_display_in(a);
                    let moved = Rect::new(a.x, a.y + delta as f32 * self.line_h, a.w, a.h)
                        .intersect(&below);
                    if moved.w > 0.0 && moved.h > 0.0 {
                        cx.set_needs_display_in(moved);
                    }
                }
                if let Some(bar) = self.h_bar_row() {
                    cx.set_needs_display_in(bar);
                }
                // Numbers appear or disappear at the end of the file.
                let last = before.line_count.min(after.line_count).saturating_sub(1);
                let g = self.gutter_width();
                let gutter = self.rows_from(last);
                cx.set_needs_display_in(Rect::new(gutter.x, gutter.y, g, gutter.h));
            } else {
                let from = edited_line.min(changed);
                cx.set_needs_display_in(self.rows_from(from));
            }
            cx.set_needs_display_in(self.track_rect());
        }
        if after.scroll != before.scroll {
            self.scroll_damage(cx, before.scroll);
        }
        // The horizontal bar came, went or changed its thumb (lines grew
        // wider or narrower).
        if after.h_bar != before.h_bar {
            for bar in [before.h_bar, after.h_bar].into_iter().flatten() {
                cx.set_needs_display_in(bar);
            }
        }
        if after.version != before.version && self.minimap {
            cx.set_needs_display_in(self.minimap_rect());
        }
        // Scrolled sideways and nothing else: the blit moved the rows, and
        // repainting the caret's would merge with the full-height strip
        // the blit uncovers (everything repainted, D-187).
        let sideways = after.scroll.1 == before.scroll.1
            && ViewState {
                scroll: before.scroll,
                h_bar: before.h_bar,
                ..after.clone()
            } == *before;
        let mut rows: Vec<usize> = if sideways {
            Vec::new()
        } else {
            vec![before.caret_line, after.caret_line]
        };
        if after.version != before.version {
            rows.push(edited_line);
            // Same line count: just the changed lines (all of them, after
            // an undo of a multi-line change).
            if let Some(d) = &dirty
                && delta == 0
            {
                rows.extend(d.clone());
            }
        }
        for (a, b) in [before.sel_lines, after.sel_lines].into_iter().flatten() {
            rows.extend(a..=b);
        }
        if before.extra != after.extra || before.virtual_col != after.virtual_col {
            for (_, (a, b)) in before.extra.iter().chain(&after.extra) {
                rows.extend(*a..=*b);
            }
        }
        rows.sort_unstable();
        rows.dedup();
        for line in rows {
            let r = self.row_rect(line);
            cx.set_needs_display_in(r);
        }
        if after.stops != before.stops {
            let mut lines: Vec<usize> = [&before.stops, &after.stops]
                .into_iter()
                .flatten()
                .map(|(r, _)| {
                    self.buffer
                        .char_to_line_col(r.start.min(self.buffer.len_chars()))
                        .0
                })
                .collect();
            lines.dedup();
            for l in lines {
                cx.set_needs_display_in(self.row_rect(l));
            }
        }
        if after.link != before.link {
            for (line, _) in [&before.link, &after.link].into_iter().flatten() {
                cx.set_needs_display_in(self.row_rect(*line));
            }
        }
        if after.hover != before.hover {
            if let Some(t) = self.tooltip_rect.take() {
                cx.set_needs_display_in(t);
            }
            if let Some(i) = after.hover {
                cx.set_needs_display_in(self.tooltip_bounds(i));
            }
        }
    }

    /// The problem whose tooltip shows: the one under the mouse, else the
    /// one F2 went to while the caret and text are as it left them.
    fn hover_now(&self) -> Option<usize> {
        let mouse = self.mouse.and_then(|(mx, my)| {
            self.diag_hitboxes
                .iter()
                .find(|(r, _)| mx >= r.x && mx <= r.x + r.w && my >= r.y && my < r.y + r.h)
                .map(|(_, i)| *i)
        });
        mouse.or_else(|| {
            let (i, caret, version) = self.problem_shown?;
            (caret == self.buffer.caret()
                && version == self.buffer.version()
                && i < self.diagnostics.len())
            .then_some(i)
        })
    }

    /// Each problem's start (chars) and its index, in the text's order.
    fn problem_starts(&self) -> Vec<(usize, usize)> {
        let rope = self.buffer.rope();
        let mut starts: Vec<(usize, usize)> = self
            .diagnostics
            .iter()
            .enumerate()
            .filter(|(_, d)| d.line < rope.len_lines())
            .map(|(i, d)| {
                let line = rope.line(d.line);
                let byte = d.start.min(line.len_bytes());
                (rope.line_to_char(d.line) + line.byte_to_char(byte), i)
            })
            .collect();
        starts.sort();
        starts
    }

    /// F2 / ⇧F2 (D-584): the caret to the next (or previous) problem's
    /// start after (or before) it, round past the end, with its message
    /// shown there. False without problems.
    fn go_to_problem(&mut self, forward: bool) -> bool {
        let starts = self.problem_starts();
        let caret = self.buffer.caret();
        let found = if forward {
            starts.iter().find(|(at, _)| *at > caret).or(starts.first())
        } else {
            starts
                .iter()
                .rev()
                .find(|(at, _)| *at < caret)
                .or(starts.last())
        };
        let Some(&(at, i)) = found else {
            return false;
        };
        self.buffer.set_caret(at, false);
        self.reveal_caret();
        self.problem_shown = Some((i, at, self.buffer.version()));
        true
    }

    /// Where the tooltip for diagnostic `i` will be drawn (estimated before
    /// painting from the monospace cell width; generous on purpose).
    fn tooltip_bounds(&self, i: usize) -> Rect {
        let Some((r, _)) = self.diag_hitboxes.iter().find(|(_, j)| *j == i) else {
            return Rect::default();
        };
        let msg = &self.diagnostics[i].message;
        let w = msg.chars().count() as f32 * self.char_w * 1.1 + 40.0;
        // Same placement as `draw`: below the underline, plus the shadow.
        let y = r.y + self.line_h + 4.0;
        Rect::new(r.x - 12.0, y - 12.0, w + 24.0, self.line_h + 12.0 + 24.0).intersect(&self.bounds)
    }

    /// Put the caret at `line`, UTF-16 `column` (an LSP position) and
    /// scroll it to the top third of the view on the next draw, as
    /// IntelliJ's navigation does. Works before the first layout too.
    pub fn go_to(&mut self, line: u32, column: u32) {
        let at = self.buffer.char_at_utf16(line, column);
        self.buffer.set_caret(at, false);
        self.center_caret = true;
    }

    /// Ensure the caret is inside the viewport.
    /// The caret's line scrolled to the middle of the view (IntelliJ's
    /// Scroll to Center; the debugger's execution point, S19). Repaint
    /// the editor after.
    pub fn center_caret(&mut self) {
        let (line, col) = self.buffer.char_to_line_col(self.buffer.caret());
        let top = (self.row_of(line) + self.wrap_sub(line, col)) as f32 * self.line_h;
        self.momentum.velocity = 0.0;
        self.scroll_y =
            self.snap((top - (self.bounds.h - self.line_h) / 2.0).clamp(0.0, self.max_scroll_y()));
    }

    fn reveal_caret(&mut self) {
        let (line, col) = self.buffer.char_to_line_col(self.buffer.caret());
        // Its row, wrapped (D-217).
        let top = (self.row_of(line) + self.wrap_sub(line, col)) as f32 * self.line_h;
        // Two lines kept above and below the caret, fewer in a view too
        // short for them (a two-line prompt): a margin over half the
        // view's height leaves no position that satisfies both sides, and
        // the scroll flipped between the top and the end on each reveal
        // (D-277).
        let margin = (self.line_h * 2.0)
            .min(((self.bounds.h - self.line_h) / 2.0).max(0.0))
            .floor();
        if top < self.scroll_y + margin {
            self.scroll_y = (top - margin).max(0.0);
        } else if top + self.line_h > self.scroll_y + self.bounds.h - margin {
            self.scroll_y = top + self.line_h - self.bounds.h + margin;
        }
        // Monospace approximation is fine for horizontal reveal; inlay
        // hints before the caret push it right. Soft-wrapped: from its
        // row's start (only tables are wider than the view, D-1096).
        let x = if self.wrap.is_some() {
            self.char_rect(self.buffer.caret()).x - self.text_x()
        } else {
            self.display_col(line, col) as f32 * self.char_w
        };
        let visible = self.text_viewport_width();
        if x < self.scroll_x {
            self.scroll_x = x - 40.0;
        } else if x > self.scroll_x + visible - self.char_w {
            self.scroll_x = x - visible + 40.0;
        }
        self.scroll_x = self.snap(self.scroll_x.clamp(0.0, self.max_scroll_x()));
        self.scroll_y = self.snap(self.scroll_y.clamp(0.0, self.max_scroll_y()));
    }

    fn page_lines(&self) -> usize {
        ((self.bounds.h / self.line_h) as usize)
            .saturating_sub(2)
            .max(1)
    }

    /// Char index under a point (logical px), using cached shaping.
    /// The (line, column) cell under `pos`, the column on the monospace
    /// grid even past the line's end (for column selection, D-211).
    fn cell_at(&self, pos: (f32, f32)) -> (usize, usize) {
        let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        let line = self.line_of_row(row);
        let line = line.min(self.buffer.line_count().saturating_sub(1));
        let col = ((pos.0 - self.text_x()) / self.char_w).round().max(0.0) as usize;
        (line, col)
    }

    fn hit(&self, x: f32, y: f32, scale: f32) -> usize {
        let row = ((y - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
        let (line, sub) = self.folded().locate(row);
        let line = line.min(self.buffer.line_count() - 1);
        // A wrapped line's row (D-217): x within its segment, as the line
        // would be drawn unwrapped; clamped to the row's columns.
        let mut clamp: Option<(usize, usize)> = None;
        let x = match self.wrap_segment(line, sub) {
            Some((start, end, indent, last)) => {
                // The first row from the display line's start (D-1092).
                let seg = if sub == 0 {
                    0.0
                } else {
                    self.display_col(line, start) as f32 * self.char_w
                };
                clamp = Some((
                    start,
                    if last {
                        end
                    } else {
                        end.saturating_sub(1).max(start)
                    },
                ));
                (x - indent as f32 * self.char_w + seg).max(self.text_x() + seg)
            }
            None => x,
        };
        let text = self.buffer.line(line);
        let d = self.display(line);
        let byte = if !d.is_empty() {
            // On the cell grid of the line as drawn, then back to the text.
            let col = ((x - self.text_x()) / self.char_w).round().max(0.0) as usize;
            let db = d
                .text
                .char_indices()
                .nth(col)
                .map_or(d.text.len(), |(b, _)| b);
            d.buffer_pos(db)
        } else {
            match self.lines.get(&hash(&text)) {
                Some(shaped) => shaped.byte_for_x((x - self.text_x()) * scale),
                None => {
                    let col = ((x - self.text_x()) / self.char_w).round().max(0.0) as usize;
                    self.buffer.line_col_to_byte(line, col)
                }
            }
        };
        let col = self.buffer.line_byte_to_col(line, byte);
        let col = match clamp {
            Some((a, b)) => col.clamp(a, b),
            None => col,
        };
        self.buffer.line_col_to_char(line, col)
    }

    fn copy(&mut self) {
        let text = self.copied_text();
        let whole_lines = self.buffer.selections().iter().all(Selection::is_empty);
        remember_copied(&text, whole_lines);
        if let Some(cb) = &mut self.clipboard {
            let _ = cb.set_text(text);
        }
    }

    /// Paste the clipboard's `text` as ⌘V does: what the file's language
    /// makes of it (D-804), else as it is.
    pub fn paste_clipboard_text(&mut self, text: &str) {
        match self.paste_transform.as_ref().and_then(|f| f(text)) {
            Some(t) => self.paste_text(&t),
            None => self.paste_text(text),
        }
    }

    /// Paste `text` as ⌘V does in code (D-587): lines copied whole go in
    /// above the caret's line, blocks take its indent. (Paste from
    /// History's choice comes here too.)
    pub fn paste_text(&mut self, text: &str) {
        let linewise = LINEWISE.with(|l| l.borrow().as_deref() == Some(text));
        // The lines it lands on, kept as a marker for its owner (imports
        // for pasted code, D-601).
        let first = self
            .buffer
            .char_to_line_col(self.buffer.sel.range().start)
            .0;
        let lines = self.buffer.line_count();
        self.buffer.paste_smart(text, linewise);
        let last = (first + self.buffer.line_count() - lines).min(self.buffer.line_count() - 1);
        let start = self.buffer.line_col_to_char(first, 0);
        let end = self.buffer.line_col_to_char(last, 0) + self.buffer.line(last).chars().count();
        if self.pasted.len() < 8 {
            let m = self.buffer.add_marker(start..end);
            self.pasted.push(m);
        }
        if self.pasted_text.len() < 8 {
            self.pasted_text.push(text.to_string());
        }
        self.reveal_caret();
    }

    /// Where code was pasted since last taken (chars; D-601).
    pub fn take_pasted(&mut self) -> Vec<Range<usize>> {
        let ids = std::mem::take(&mut self.pasted);
        ids.into_iter()
            .filter_map(|m| {
                let r = self.buffer.marker(m);
                self.buffer.remove_marker(m);
                r
            })
            .collect()
    }

    /// The text pasted since last taken (S23: checks of pasted code).
    pub fn take_pasted_text(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pasted_text)
    }

    /// Whether code was pasted since last taken.
    pub fn has_pasted(&self) -> bool {
        !self.pasted.is_empty()
    }

    /// Next / Previous Change (D-587): the caret to the start of the next
    /// (or previous) changed lines' marker, round past the end.
    fn go_to_change(&mut self, forward: bool) -> bool {
        let line = self.buffer.char_to_line_col(self.buffer.caret()).0;
        let mut starts: Vec<usize> = self.changes.iter().map(|c| c.lines.start).collect();
        starts.sort_unstable();
        starts.dedup();
        let last = self.buffer.line_count().saturating_sub(1);
        let to = if forward {
            starts.iter().find(|&&l| l > line).or(starts.first())
        } else {
            starts.iter().rev().find(|&&l| l < line).or(starts.last())
        };
        let Some(&to) = to else {
            return false;
        };
        let at = self.buffer.line_col_to_char(to.min(last), 0);
        self.buffer.set_caret(at, false);
        self.reveal_caret();
        true
    }

    /// What Copy takes, from every caret (D-211): the selections, a line
    /// each; with none, the carets' lines (JetBrains: copy with no
    /// selection copies the line).
    fn copied_text(&self) -> String {
        let carets = self.buffer.carets_in_order();
        if carets.iter().all(Selection::is_empty) {
            let mut lines: Vec<usize> = carets
                .iter()
                .map(|c| self.buffer.char_to_line_col(c.head).0)
                .collect();
            lines.dedup();
            lines
                .into_iter()
                .map(|l| format!("{}\n", self.buffer.line(l)))
                .collect()
        } else {
            let rope = self.buffer.rope();
            carets
                .iter()
                .filter(|c| !c.is_empty())
                .map(|c| rope.slice(c.range()).to_string())
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    /// Write the buffer to its file (if it has one).
    pub fn save(&mut self) {
        let Some(path) = &self.path else {
            self.status = Some("No file to save to (start with a path to edit a file)".into());
            return;
        };
        // Trailing spaces go first, as the settings say (D-593).
        if let Some((all, keep)) = self.strip_on_save {
            self.buffer.strip_trailing_spaces(all, keep);
        }
        // With or without a final line break, as EditorConfig says (S21).
        if let Some(on) = self.final_newline {
            self.buffer.set_final_newline(on);
        }
        // In the file's own line separator and encoding (D-146).
        let format = self.buffer.format();
        let (bytes, not_encoded) = oxide_text::encode_or_text(&self.buffer.text(), &format);
        let written = if SAFE_WRITE.load(std::sync::atomic::Ordering::Relaxed) {
            write_safely(path, &bytes)
        } else {
            std::fs::write(path, bytes)
        };
        match written {
            Ok(()) => {
                self.buffer.mark_saved();
                self.status = Some(match not_encoded {
                    None => format!("Saved {}", path.display()),
                    // Text its binary format can't say, for now.
                    Some(why) => format!(
                        "Saved {} as text, not as {}: {why}",
                        path.display(),
                        format.encoding_label()
                    ),
                });
            }
            Err(e) => self.status = Some(format!("Save failed: {e}")),
        }
    }

    /// Commands (ADR 0002): caret motion, selection, editing, clipboard,
    /// undo and IDE actions. Returns whether the action was handled.
    fn command(&mut self, action: &Action) -> bool {
        use oxide_ui::kit::actions::*;
        // Moves go by the rows shown (D-212).
        self.prune_folds();
        let folded = self.folded().clone();
        self.buffer.folded = folded;
        if self.fold_command(action) {
            self.reveal_caret();
            return true;
        }
        if *action == NEXT_ERROR || *action == PREVIOUS_ERROR {
            return self.go_to_problem(*action == NEXT_ERROR);
        }
        // The rest of S1 (D-587).
        if *action == NEXT_CHANGE || *action == PREVIOUS_CHANGE {
            return self.go_to_change(*action == NEXT_CHANGE);
        }
        // S19's editing and caret actions.
        if let Some(done) = self.sweep_command(action) {
            return done;
        }
        let moved = if *action == MATCH_BRACE {
            Some(self.buffer.match_brace())
        } else if *action == CODE_BLOCK_START || *action == CODE_BLOCK_END {
            Some(self.buffer.block_edge(*action == CODE_BLOCK_END))
        } else if *action == MOVE_ELEMENT_LEFT || *action == MOVE_ELEMENT_RIGHT {
            Some(self.buffer.move_element(*action == MOVE_ELEMENT_RIGHT))
        } else {
            None
        };
        if let Some(moved) = moved {
            if moved {
                self.reveal_caret();
            }
            return moved;
        }
        if *action == START_NEW_LINE && !self.gutter {
            // A plain text box: ⇧⏎ goes on to be a newline (D-587).
            return false;
        }
        if *action == START_NEW_LINE || *action == START_NEW_LINE_BEFORE {
            // The language's own first (D-674: a Markdown table's new row).
            let own = *action == START_NEW_LINE && self.buffer.key(oxide_text::Key::ShiftEnter);
            if !own {
                self.buffer.start_new_line(*action == START_NEW_LINE_BEFORE);
            }
            self.reveal_caret();
            return true;
        }
        if *action == COMPLETE_STATEMENT {
            self.buffer.complete_statement();
            self.reveal_caret();
            return true;
        }
        if *action == PASTE_PLAIN {
            let text = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok());
            if let Some(t) = text {
                self.buffer.paste(&t);
                self.reveal_caret();
            }
            return true;
        }
        if *action == COLUMN_MODE {
            self.column_mode = !self.column_mode;
            self.column_block = None;
            return true;
        }
        if *action == TOGGLE_SOFT_WRAP {
            self.set_soft_wrap(!self.soft_wrap);
            // Every row moved: repaint it all.
            self.fold_generation += 1;
            self.reveal_caret();
            return true;
        }
        if self.column_mode && self.column_move(action) {
            self.reveal_caret();
            return true;
        }
        self.column_block = None;
        let page = self.page_lines();
        let a = action;
        let motions = [
            (MOVE_UP, Motion::Up, false),
            (MOVE_DOWN, Motion::Down, false),
            (MOVE_LEFT, Motion::Left, false),
            (MOVE_RIGHT, Motion::Right, false),
            (MOVE_WORD_LEFT, Motion::WordLeft, false),
            (MOVE_WORD_RIGHT, Motion::WordRight, false),
            (MOVE_TO_BEGINNING_OF_LINE, Motion::LineStart, false),
            (MOVE_TO_END_OF_LINE, Motion::LineEnd, false),
            (MOVE_TO_BEGINNING_OF_DOCUMENT, Motion::DocStart, false),
            (MOVE_TO_END_OF_DOCUMENT, Motion::DocEnd, false),
            (PAGE_UP, Motion::PageUp(page), false),
            (PAGE_DOWN, Motion::PageDown(page), false),
            (MOVE_UP_SEL, Motion::Up, true),
            (MOVE_DOWN_SEL, Motion::Down, true),
            (MOVE_LEFT_SEL, Motion::Left, true),
            (MOVE_RIGHT_SEL, Motion::Right, true),
            (MOVE_WORD_LEFT_SEL, Motion::WordLeft, true),
            (MOVE_WORD_RIGHT_SEL, Motion::WordRight, true),
            (MOVE_TO_BEGINNING_OF_LINE_SEL, Motion::LineStart, true),
            (MOVE_TO_END_OF_LINE_SEL, Motion::LineEnd, true),
            (MOVE_TO_BEGINNING_OF_DOCUMENT_SEL, Motion::DocStart, true),
            (MOVE_TO_END_OF_DOCUMENT_SEL, Motion::DocEnd, true),
            (PAGE_UP_SEL, Motion::PageUp(page), true),
            (PAGE_DOWN_SEL, Motion::PageDown(page), true),
        ];
        // CamelHumps (S23): the setting, or the other mode for the
        // `…InDifferentHumpsMode` actions.
        let humps = camel_humps().0;
        self.buffer.virtual_space = VIRTUAL_SPACE.with(std::cell::Cell::get);
        let other = [
            (MOVE_WORD_LEFT_HUMPS, Motion::WordLeft, false),
            (MOVE_WORD_RIGHT_HUMPS, Motion::WordRight, false),
            (MOVE_WORD_LEFT_HUMPS_SEL, Motion::WordLeft, true),
            (MOVE_WORD_RIGHT_HUMPS_SEL, Motion::WordRight, true),
        ];
        self.buffer.camel_humps = humps;
        if let Some((_, motion, extend)) = motions.iter().find(|(m, _, _)| m == a) {
            self.buffer.move_caret(*motion, *extend);
        } else if let Some((_, motion, extend)) = other.iter().find(|(m, _, _)| m == a) {
            self.buffer.camel_humps = !humps;
            self.buffer.move_caret(*motion, *extend);
            self.buffer.camel_humps = humps;
        } else if *a == DELETE_WORD_BACKWARD_HUMPS {
            self.buffer.camel_humps = !humps;
            self.buffer.delete_word_left();
            self.buffer.camel_humps = humps;
        } else if *a == DELETE_WORD_FORWARD_HUMPS {
            self.buffer.camel_humps = !humps;
            self.buffer.delete_word_right();
            self.buffer.camel_humps = humps;
        } else if *a == DELETE_WORD_FORWARD {
            self.buffer.delete_word_right();
        } else if *a == DELETE_BACKWARD {
            self.buffer.backspace();
        } else if *a == DELETE_FORWARD {
            self.buffer.delete_forward();
        } else if *a == DELETE_WORD_BACKWARD {
            self.buffer.delete_word_left();
        } else if *a == DELETE_LINE {
            self.buffer.delete_lines();
        } else if *a == INSERT_NEWLINE && !self.snippet.as_ref().is_some_and(|s| s.template) {
            self.buffer.newline();
        } else if (*a == INSERT_TAB
            || (*a == INSERT_NEWLINE && self.snippet.as_ref().is_some_and(|s| s.template)))
            && self.snippet.is_some()
        {
            // Next stop; at the end ($0, $END$) the session ends.
            let at = self.snippet.as_ref().map_or(0, |s| s.at);
            self.select_stop(at + 1);
            return true;
        } else if *a == INSERT_BACKTAB && self.snippet.is_some() {
            let at = self.snippet.as_ref().map_or(0, |s| s.at);
            self.select_stop(at.saturating_sub(1));
            return true;
        } else if *a == INSERT_BACKTAB {
            // The language's own (D-674: a list item out a level, a
            // table's previous cell).
            self.buffer.key(oxide_text::Key::BackTab);
        } else if *a == INSERT_TAB {
            self.buffer.tab();
        } else if *a == CANCEL {
            // Escape ends a snippet, clears a selection, else travels on.
            if self.snippet.is_some() {
                self.end_snippet();
                return true;
            }
            // Then the other carets (D-211), then the selection.
            if self.buffer.has_extra_carets() {
                self.buffer.clear_extra_carets();
                return true;
            }
            if self.buffer.sel.is_empty() {
                return false;
            }
            let at = self.buffer.caret();
            self.buffer.set_caret(at, false);
        } else if *a == SELECT_ALL {
            self.buffer.select_all();
        } else if *a == COPY {
            self.copy();
            return true;
        } else if *a == CUT {
            self.copy();
            if self.buffer.selections().iter().all(Selection::is_empty) {
                self.buffer.delete_lines();
            } else {
                self.buffer.insert("");
            }
        } else if *a == ADD_NEXT_OCCURRENCE {
            self.buffer.add_next_occurrence();
        } else if *a == UNSELECT_OCCURRENCE {
            self.buffer.remove_newest_caret();
        } else if *a == SELECT_ALL_OCCURRENCES {
            self.buffer.select_all_occurrences();
        } else if *a == CARETS_TO_LINE_ENDS {
            self.buffer.carets_to_line_ends();
        } else if *a == CLONE_CARET_ABOVE {
            self.buffer.clone_caret(false);
        } else if *a == CLONE_CARET_BELOW {
            self.buffer.clone_caret(true);
        } else if *a == PASTE && self.on_paste.as_mut().is_some_and(|f| f()) {
            // Taken by the owner (files or an image; D-285).
        } else if *a == PASTE {
            let text = self.clipboard.as_mut().and_then(|cb| cb.get_text().ok());
            if let Some(t) = text {
                self.paste_clipboard_text(&t);
            }
        } else if *a == UNDO {
            self.buffer.undo();
        } else if *a == REDO {
            self.buffer.redo();
        } else if *a == DUPLICATE_LINE {
            self.buffer.duplicate();
        } else if *a == COMMENT_LINE {
            self.comment_lines();
        } else if *a == COMMENT_BLOCK {
            self.comment_block();
        } else if *a == MOVE_LINE_UP || *a == MOVE_LINE_DOWN {
            // Marks go with their lines (one caret; D-251).
            let (first, last) = self.buffer.selection_lines();
            let n = self.buffer.line_count();
            let blocks = if *a == MOVE_LINE_DOWN {
                (last + 1 < n).then(|| (first..=last, last + 1..=last + 1))
            } else {
                (first > 0).then(|| (first - 1..=first - 1, first..=last))
            };
            let version = self.buffer.version();
            self.buffer.move_lines(*a == MOVE_LINE_DOWN);
            if let Some((upper, lower)) = blocks
                && self.buffer.version() != version
                && !self.buffer.has_extra_carets()
            {
                self.swap_marks(&upper, &lower);
            }
        } else if (*a == EXTEND_SELECTION || *a == SHRINK_SELECTION)
            && let Some(r) = self.pending_selection.take()
        {
            self.buffer.set_caret(r.start, false);
            self.buffer.set_caret(r.end, true);
        } else if (*a == MOVE_STATEMENT_UP || *a == MOVE_STATEMENT_DOWN)
            && let Some((upper, lower)) = self.pending_swap.take()
        {
            self.swap_marks(&upper, &lower);
            self.buffer.swap_line_blocks(upper, lower);
        } else if *a == JOIN_LINES {
            let token = self.comments.line.clone();
            self.buffer.join_lines(token.as_deref());
        } else if *a == TOGGLE_CASE {
            self.buffer.toggle_case();
        } else if *a == SAVE_ALL {
            // Its owner saves every file, with its actions on save (D-593).
            if self.owner_saves {
                return false;
            }
            self.save();
            return true;
        } else {
            return false;
        }
        self.reveal_caret();
        true
    }

    /// Raw keys only insert text; everything else is an action.
    fn key(&mut self, cx: &EventCx, key: &winit::event::KeyEvent) -> bool {
        let m = cx.modifiers();
        match key.text.as_deref() {
            Some(t)
                if !m.super_key()
                    && !m.control_key()
                    && !t.is_empty()
                    && t.chars().all(|c| !c.is_control()) =>
            {
                if self.holds_space(t) {
                    return true;
                }
                // What the keyboard types pairs brackets and quotes (D-583).
                self.buffer.type_text(t);
                self.reveal_caret();
                true
            }
            _ => false,
        }
    }

    /// Sticky headers over the top rows (D-141): each a block's first line
    /// (number and coloured text) on the editor's background, deepest drawn
    /// first so an outer header covers an inner one sliding under it. The
    /// last one has a light border below and a soft shadow.
    fn draw_sticky(&mut self, cx: &mut DrawCx) {
        let headers = self.sticky();
        if headers != self.sticky_drawn {
            // Whatever this frame's damage didn't cover (a parse that just
            // landed changed them), repaint next frame.
            for a in [
                self.sticky_area(&self.sticky_drawn),
                self.sticky_area(&headers),
            ]
            .into_iter()
            .flatten()
            {
                cx.set_needs_display_in_at(a, Instant::now());
            }
            self.sticky_drawn = headers.clone();
        }
        if headers.is_empty() {
            return;
        }
        let b = self.bounds;
        let s = cx.scale;
        let c = self.content_rect();
        let gutter = self.gutter_width();
        let fold_w = self.fold_w();
        let text_x = self.text_x();
        let last = headers.len() - 1;
        if let Some(styles) = self.styles.clone() {
            for &(line, _) in &headers {
                if !self.line_spans.contains_key(&line) {
                    let rows = styles.line_styles(&self.buffer.rope(), line..line + 1);
                    let rows = self.with_highlighter(rows, line);
                    if let Some(sp) = rows.into_iter().next() {
                        self.line_spans.insert(line, sp);
                    }
                }
            }
        }
        cx.scene.push_clip(c);
        for (i, &(line, top)) in headers.iter().enumerate().rev() {
            cx.scene.push_layer();
            let y = ((b.y + top) * s).round() / s;
            let row = Rect::new(c.x, y, c.w, self.line_h);
            if i == last {
                // A very slight shadow, only under the last header.
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(c.x, y + self.line_h - 4.0, c.w, 6.0),
                        theme::EDITOR_SHADOW.get(),
                    )
                    .blur(4.0),
                );
            }
            cx.scene.quad(Quad::fill(row, theme::BG.get()));
            cx.scene.quad(Quad::fill(
                Rect::new(c.x, y, gutter, self.line_h),
                theme::GUTTER.get(),
            ));
            if self.gutter {
                cx.scene.quad(Quad::fill(
                    Rect::new(c.x + gutter - 1.0, y, 1.0, self.line_h),
                    theme::SHELL.get(),
                ));
            }
            if i == last {
                // The light line that also separates the editor from its
                // tabs.
                cx.scene.quad(Quad::fill(
                    Rect::new(c.x, y + self.line_h - 1.0, c.w, 1.0),
                    theme::SHELL.get(),
                ));
            }
            if self.visuals.line_numbers {
                let style = self.number_style();
                let number_text = self.number_text(line);
                let number_right = self.number_right();
                let num = self.numbers.entry((line, false)).or_insert_with(|| {
                    cx.text
                        .shape_line(&number_text, &[], theme::LINE_NUMBER.get(), &style, s)
                });
                let nx = b.x + gutter - fold_w - number_right - num.width / s;
                let ny = ((y + (self.line_h - num.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, num, (nx, ny));
            }
            cx.scene.push_clip(self.text_rect());
            let disp = self.display(line);
            let shaped = self.shaped(cx, line, &disp);
            cx.text.paint_line(cx.scene, &shaped, (text_x, y));
            cx.scene.pop_clip();
        }
        cx.scene.pop_clip();
    }

    /// The sticky header under `pos`, if any: its line.
    fn sticky_at(&self, pos: (f32, f32)) -> Option<usize> {
        let c = self.content_rect();
        if pos.0 < c.x || pos.0 >= c.x + c.w {
            return None;
        }
        // The topmost header drawn at that height (outer ones cover inner).
        self.sticky_drawn
            .iter()
            .find(|&&(_, top)| {
                let y = self.bounds.y + top;
                pos.1 >= y && pos.1 < y + self.line_h
            })
            .map(|&(line, _)| line)
    }

    /// The selections drawn on display row `row` (D-245): which caret's,
    /// from and to x (window px). A wrapped line's row holds only its own
    /// columns; a rendered doc comment's rows hold none.
    #[allow(clippy::too_many_arguments)]
    fn selection_spans(
        &mut self,
        cx: &mut DrawCx,
        row: usize,
        carets: &[Selection],
        caret_line: usize,
        text_x: f32,
        text_clip: Rect,
        docs: &HashMap<usize, RenderedDoc>,
    ) -> Vec<(usize, f32, f32)> {
        let (line, sub) = self.folded().locate(row);
        if docs.contains_key(&line) {
            return Vec::new();
        }
        let line_start = self.buffer.rope().line_to_char(line);
        let line_len = self.buffer.line_len(line);
        let hits: Vec<(usize, Range<usize>)> = carets
            .iter()
            .map(Selection::range)
            .enumerate()
            .filter(|(_, r)| {
                !r.is_empty() && r.start <= line_start + line_len && r.end >= line_start
            })
            .collect();
        if hits.is_empty() {
            return Vec::new();
        }
        let disp = if self.preedit.is_some() && line == caret_line {
            inlay::Display::default()
        } else {
            self.display(line)
        };
        let shaped = self.shaped(cx, line, &disp);
        let s = cx.scale;
        let x_of = |b: usize| shaped.x_for_byte(disp.caret_pos(b)) / s;
        let byte = |c: usize| self.buffer.line_col_to_byte(line, c);
        // As `draw` places a wrapped line's row (D-217).
        let (text_x, cols) = match self.wrap_segment(line, sub) {
            Some((start, end, indent, last)) => {
                let seg_x = if sub == 0 {
                    0.0
                } else {
                    shaped.x_for_byte(disp.text_pos(byte(start))) / s
                };
                let left = text_x + indent as f32 * self.char_w;
                let right = if last {
                    text_clip.x + text_clip.w
                } else {
                    left + shaped.x_for_byte(disp.text_pos(byte(end))) / s - seg_x
                };
                let from = if sub == 0 { text_clip.x } else { left };
                (left - seg_x, Some((from, right)))
            }
            None => (text_x, None),
        };
        hits.into_iter()
            .filter_map(|(i, sel)| {
                let c0 = sel.start.saturating_sub(line_start).min(line_len);
                let c1 = (sel.end - line_start).min(line_len);
                let x0 = text_x + x_of(byte(c0));
                let mut x1 = text_x + x_of(byte(c1));
                if sel.end > line_start + line_len {
                    x1 += self.char_w; // show the selected newline
                }
                let (x0, x1) = match cols {
                    Some((from, to)) => (x0.max(from), x1.min(to)),
                    None => (x0, x1),
                };
                // On device pixels, so the inward corners' fillets meet the
                // rows exactly (D-246).
                let (x0, x1) = ((x0 * s).round() / s, (x1 * s).round() / s);
                (x1 > x0).then_some((i, x0, x1))
            })
            .collect()
    }

    fn shaped(&mut self, cx: &mut DrawCx, line: usize, d: &inlay::Display) -> ShapedLine {
        if !d.is_empty() {
            // With hints: the display line, its spans moved around them.
            let base = match self.line_spans.get(&line) {
                Some(sp) => sp.clone(),
                None => (self.highlight)(&self.buffer.line(line))
                    .into_iter()
                    .map(|(r, color)| {
                        (
                            r,
                            SpanStyle {
                                color,
                                ..SpanStyle::default()
                            },
                        )
                    })
                    .collect(),
            };
            let spans = d.spans(&base);
            let key = hash_with_spans(&d.text, &spans);
            if let Some(s) = self.lines.get(&key) {
                return s.clone();
            }
            let shaped = cx.text.shape_line_styled(
                &d.text,
                &spans,
                theme::CODE.get(),
                &self.style,
                cx.scale,
            );
            self.lines.insert(key, shaped.clone());
            return shaped;
        }
        let text = self.buffer.line(line);
        // The cache key covers the colours too: a line's text can stay the
        // same while its highlighting changes (an opened block comment).
        let spans = self.line_spans.get(&line).cloned();
        let key = match &spans {
            Some(sp) => hash_with_spans(&text, sp),
            None => hash(&text),
        };
        if let Some(s) = self.lines.get(&key) {
            return s.clone();
        }
        let shaped = match spans {
            Some(spans) => {
                cx.text
                    .shape_line_styled(&text, &spans, theme::CODE.get(), &self.style, cx.scale)
            }
            None => {
                let spans = (self.highlight)(&text);
                cx.text
                    .shape_line(&text, &spans, theme::CODE.get(), &self.style, cx.scale)
            }
        };
        self.lines.insert(key, shaped.clone());
        shaped
    }

    fn measure_cell(&mut self, text: &mut oxide_render::TextSystem, scale: f32) {
        if self.cache_scale != scale {
            self.lines.clear();
            self.numbers.clear();
            self.cache_scale = scale;
            let m = text.shape_line("0000000000", &[], theme::TEXT.get(), &self.style, scale);
            self.char_w = m.width / scale / 10.0;
            // The numbers' size, as shaped (its advances round to device
            // pixels apart from the text's): the blame column's measure.
            let n = text.shape_line(
                "0000000000",
                &[],
                theme::TEXT.get(),
                &self.number_style(),
                scale,
            );
            self.number_cw = n.width / scale / 10.0;
            self.sync_annotation_w();
        }
    }
}

impl Widget for EditorView {
    /// The floating button's glass reads past it: anything changing there
    /// changes it.
    fn backdrop_area(&self, _frame: Rect) -> Option<Rect> {
        self.floating_rect().map(|r| self.floating_glass(r).area())
    }

    /// As IntelliJ's: an I-beam over text, an arrow over the gutter,
    /// scrollbars and sticky headers, a pointing hand over a gutter icon, a
    /// line number (its breakpoint dot, D-243) or a ⌘-hovered link.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        use winit::window::CursorIcon;
        // Selecting keeps the I-beam, whatever scrolls under the press.
        if self.dragging {
            return Some(CursorIcon::Text);
        }
        let over = |r: Option<Rect>| r.is_some_and(|r| contains(&r, pos));
        if self.sticky_at(pos).is_some()
            || over(self.floating_rect())
            || over(self.problems_widget())
            || over(self.h_bar_row())
        {
            None
        } else if self.marker_at(pos).is_some()
            || self.change_at(pos).is_some()
            || self.number_line(pos).is_some()
            || self.hint_part_at(pos).is_some()
        {
            Some(CursorIcon::Pointer)
        } else if self.table_marker_at(pos).is_some() {
            // IntelliJ's table bars keep the arrow.
            None
        } else if contains(&self.text_rect(), pos) {
            // The candidate is there only while ⌘ is held.
            Some(if self.link_candidate.is_some() {
                CursorIcon::Pointer
            } else {
                CursorIcon::Text
            })
        } else {
            None
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        if !self.gutter {
            return None;
        }
        // A coverage bar: its line's hits (S14).
        let x = self.coverage_x();
        if !self.coverage.is_empty() && pos.0 >= x - 2.0 && pos.0 < x + CHANGE_W + 2.0 {
            let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
            if let Some((c, hits)) = self.coverage.get(&self.line_of_row(row)) {
                return Some(match c {
                    Coverage::None => "Not covered".to_string(),
                    Coverage::Partial => format!("Hits: {hits} (a branch not taken)"),
                    Coverage::Full => format!("Hits: {hits}"),
                });
            }
        }
        // The variable's lifetime (S23): what it is.
        if let Some(l) = &self.lifetime
            && pos.0 >= x - 2.0
            && pos.0 < x + CHANGE_W + 2.0
        {
            let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
            if (*l.used.start()..=l.held_to).contains(&self.line_of_row(row)) {
                return Some(l.tip.clone());
            }
        }
        let at = self.marker_at(pos)?;
        self.marker_tips
            .iter()
            .find(|(k, _)| *k == at)
            .map(|(_, t)| t.clone())
    }

    /// Shaped lines and numbers are in the old theme's colours (D-339).
    /// The owner restyles syntax (`set_styles`) for the new one.
    fn theme_changed(&mut self) {
        self.lines.clear();
        self.numbers.clear();
        self.line_spans.clear();
        // Restyled at the next `restyle_if_changed`.
        self.restyled_for = None;
    }

    fn style(&self) -> taffy::Style {
        taffy::Style {
            flex_grow: 1.0,
            min_size: taffy::Size {
                width: taffy::LengthPercentageAuto::length(0.0),
                height: taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        self.measure_cell(cx.text, cx.scale);
        (0.0, 0.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        // Edits through another view of the text (the workbench also
        // repaints us for them).
        self.buffer.catch_up();
        let bounds = cx.bounds();
        self.bounds = bounds;
        self.measure_cell(cx.text, cx.scale);
        if self.center_caret && bounds.h > 0.0 {
            self.center_caret = false;
            let (line, _) = self.buffer.char_to_line_col(self.buffer.caret());
            let top = self.row_of(line) as f32 * self.line_h;
            // Already comfortably visible: don't move.
            if top < self.scroll_y + self.line_h
                || top > self.scroll_y + bounds.h - 2.0 * self.line_h
            {
                self.scroll_y = top - bounds.h / 3.0;
            }
            self.scroll_x = 0.0;
        }
        self.scroll_y = self.snap(self.scroll_y.clamp(0.0, self.max_scroll_y()));
        if self.scroll_x != 0.0 {
            self.scroll_x = self.snap(self.scroll_x.clamp(0.0, self.max_scroll_x()));
        }
        // Soft wrap for this width and text (D-217).
        let wraps = self.wrap_generation;
        self.sync_wrap();
        if self.wrap_generation != wraps && self.wrap.is_some() {
            // Rows changed outside this frame's damage: everything next.
            cx.set_needs_display_in_at(bounds, Instant::now());
        }
        // A caret put inside a fold from outside (a go-to, a search):
        // open it, and repaint everything next frame (rows moved).
        if self.open_folds_at_carets() | self.apply_pending_folds() {
            cx.set_needs_display_in_at(bounds, Instant::now());
        }
        // Still waiting for a parse to restore folds: look again shortly.
        if !self.pending_folds.is_empty() {
            cx.set_needs_display_in_at(
                Rect::new(bounds.x, bounds.y, 1.0, 1.0),
                Instant::now() + Duration::from_millis(50),
            );
        }
        let s = cx.scale;
        let gutter = self.gutter_width();
        let fold_w = self.fold_w();
        let text_x = self.text_x();
        let focused = cx.is_focused() && cx.is_window_focused();

        cx.scene.quad(Quad::fill(bounds, theme::BG.get()));
        cx.scene.quad(Quad::fill(
            Rect::new(bounds.x, bounds.y, gutter, bounds.h),
            theme::GUTTER.get(),
        ));
        // A hairline between the gutter and the code (D-163), its last
        // column: it doesn't move with the text.
        if self.gutter {
            cx.scene.quad(Quad::fill(
                Rect::new(bounds.x + gutter - 1.0, bounds.y, 1.0, bounds.h),
                theme::SHELL.get(),
            ));
        }

        let (caret_line, caret_col) = self.buffer.char_to_line_col(self.buffer.caret());
        // Every caret (D-211): selections, the caret lines highlighted, and
        // the carets besides the primary (drawn after the text).
        let carets = self.buffer.carets_in_order();
        let caret_rows: std::collections::HashSet<usize> = carets
            .iter()
            .filter(|c| c.is_empty())
            .map(|c| self.buffer.char_to_line_col(c.head).0)
            .collect();
        let primary = self.buffer.caret();
        let mut extra_carets: Vec<Rect> = Vec::new();
        let mut primary_caret: Option<Rect> = None;
        let now = Instant::now();
        let mut arriving_rows: Vec<ArrivingRow> = Vec::new();
        // The rows in view and the lines on them (folds skip lines, D-212).
        let first = (self.scroll_y / self.line_h) as usize;
        let last = (((self.scroll_y + bounds.h) / self.line_h) as usize + 1).min(self.row_count());
        // Hint rows (D-481) aren't the text's: drawn on their own below.
        let mut hint_rows: Vec<(usize, usize)> = Vec::new();
        let shown: Vec<(usize, usize, usize)> = (first..last.max(first))
            .filter_map(|row| {
                let f = self.folded();
                if let Some((line, ..)) = f.hint_at(row) {
                    hint_rows.push((row, line));
                    return None;
                }
                let (line, sub) = f.locate(row);
                Some((row, line, sub))
            })
            .collect();
        // Pull styles for exactly the lines being repainted (D-366: not
        // every line in view when only a caret's row is; a line never
        // styled is pulled too), a run of consecutive lines at a time.
        // The others keep the styles they were last painted with, which
        // is what `restyle` compares new ones against.
        if let Some(styles) = self.styles.clone() {
            let line_h = self.line_h;
            let scroll_y = self.scroll_y;
            // A row is its gutter and text: not the minimap's column or
            // the scrollbar's, which a scroll repaints top to bottom.
            let right = if self.minimap {
                self.minimap_rect().x
            } else {
                self.track_rect().x
            };
            let row_w = (right - bounds.x).max(0.0);
            let pull: Vec<(usize, usize, usize)> = shown
                .iter()
                .copied()
                .filter(|&(row, line, _)| {
                    let y = bounds.y + row as f32 * line_h - scroll_y;
                    !self.line_spans.contains_key(&line)
                        || cx.scene.shows(Rect::new(bounds.x, y, row_w, line_h))
                })
                .collect();
            let mut i = 0;
            while i < pull.len() {
                let mut j = i + 1;
                while j < pull.len() && pull[j].1 == pull[j - 1].1 + 1 {
                    j += 1;
                }
                let (a, b) = (pull[i].1, pull[j - 1].1 + 1);
                let rows = styles.line_styles(&self.buffer.rope(), a..b);
                let rows = self.with_highlighter(rows, a);
                for (k, spans) in rows.into_iter().enumerate() {
                    self.line_spans.insert(a + k, spans);
                }
                i = j;
            }
            if self.line_spans.len() > 2048 {
                let keep: std::collections::HashSet<usize> = shown.iter().map(|s| s.1).collect();
                self.line_spans.retain(|l, _| keep.contains(l));
            }
        }
        let text_clip = self.text_rect();
        let blink = self
            .caret_blink
            .then(|| oxide_ui::kit::Blink::new(self.blink_epoch, BLINK));
        self.diag_hitboxes.clear();
        // Folds (D-212): the collapsed ones' first lines (and last), and
        // the blocks that can fold starting in view (their markers show
        // while the mouse is over the gutter).
        let collapsed_at: HashMap<usize, usize> =
            self.collapsed().iter().map(|f| (f.1, f.2)).collect();
        let block_starts: std::collections::HashSet<usize> = match (shown.first(), shown.last()) {
            (Some(a), Some(b)) if fold_w > 0.0 && self.fold_opacity() > 0.0 => self
                .blocks_in(a.1..b.1 + 1)
                .into_iter()
                .map(|b| b.0)
                .collect(),
            _ => Default::default(),
        };
        self.fold_markers_drawn.clear();
        // Rendered doc comments (D-215) by first line; raw ones in view get
        // a book in the gutter while the mouse is over it.
        let docs: HashMap<usize, RenderedDoc> = self
            .rendered_docs()
            .into_iter()
            .map(|d| (d.first, d))
            .collect();
        let raw_docs: std::collections::HashSet<usize> = match (shown.first(), shown.last()) {
            (Some(a), Some(b)) if self.gutter && self.fold_opacity() > 0.0 => self
                .doc_blocks_in(a.1..b.1 + 1)
                .into_iter()
                .map(|d| d.0)
                .filter(|l| !docs.contains_key(l))
                .collect(),
            _ => Default::default(),
        };
        self.doc_link_boxes.clear();
        // Every row's selections, and the rows just past the view's: a
        // row's corners round where its neighbours' don't cover them
        // (D-245), the same whether it's drawn fresh or blitted.
        let mut sel_spans: HashMap<usize, Vec<(usize, f32, f32)>> = HashMap::new();
        if carets.iter().any(|c| !c.is_empty()) {
            for row in first.saturating_sub(1)..(last + 1).min(self.row_count()) {
                let spans =
                    self.selection_spans(cx, row, &carets, caret_line, text_x, text_clip, &docs);
                if !spans.is_empty() {
                    sel_spans.insert(row, spans);
                }
            }
        }

        self.draw_hints(cx, &hint_rows, text_clip);
        let tables = self.tables().filter(|l| l.options.markers);
        for &(row, line, sub) in &shown {
            let y = bounds.y + row as f32 * self.line_h - self.scroll_y;
            // A labelled fold (D-297): one quiet row across the text, its
            // label after a "⋯", instead of the line.
            if sub == 0
                && let Some(label) = self.fold_label(line).map(str::to_string)
            {
                let content = self.content_rect();
                let band = Rect::new(content.x, y, content.w, self.line_h);
                cx.scene.quad(Quad::fill(band, FOLD_ROW.get()));
                let style = self.number_style();
                let shaped = cx.text.shape_line(
                    &format!("\u{22ef}  {label}"),
                    &[],
                    theme::LINE_NUMBER.get(),
                    &style,
                    s,
                );
                let ty = ((y + (self.line_h - shaped.height / s) / 2.0) * s).round() / s;
                cx.text
                    .paint_line(cx.scene, &shaped, (content.x + 12.0, ty));
                continue;
            }
            if let Some(d) = docs.get(&line) {
                // A guide bar where the comment starts, the text after it.
                let bar = text_x + d.indent as f32 * self.char_w;
                cx.scene.push_clip(text_clip);
                cx.scene.quad(Quad::fill(
                    Rect::new((bar * s).round() / s, y, 2.0, self.line_h),
                    DOC_GUIDE.get(),
                ));
                cx.scene.pop_clip();
                if let Some(r) = d.rows.get(sub) {
                    let x = bar + 2.0 * self.char_w;
                    self.draw_doc_row(cx, r, x, y, text_clip);
                }
                if sub == 0 && self.gutter {
                    let m = self.marker_rect(line);
                    let at = (
                        (m.x * s).round() / s,
                        ((y + (self.line_h - 14.0) / 2.0) * s).round() / s,
                    );
                    cx.text
                        .paint_icon(cx.scene, oxide_ui::icons::doc_edit(), at, 14.0, 1.0);
                }
                continue;
            }
            if raw_docs.contains(&line) && !self.markers.iter().any(|(l, _)| *l == line) {
                let m = self.marker_rect(line);
                self.fold_markers_drawn.push(m);
                let at = (
                    (m.x * s).round() / s,
                    ((y + (self.line_h - 14.0) / 2.0) * s).round() / s,
                );
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::doc_read(),
                    at,
                    14.0,
                    self.fold_opacity(),
                );
            }
            // Where the execution line is being dragged to (S22): its
            // colour, fainter.
            if let Some((from, to)) = self.exec_drag
                && to == line
                && from != line
            {
                let c = EXECUTION_LINE.get();
                cx.scene.quad(Quad::fill(
                    Rect::new(bounds.x, y, bounds.w - self.right_w(), self.line_h),
                    oxide_render::Color { a: c.a * 0.5, ..c },
                ));
            }
            // The line execution stopped on (D-167).
            if self.execution_line == Some(line) {
                cx.scene.quad(Quad::fill(
                    Rect::new(
                        bounds.x + gutter,
                        y,
                        bounds.w - gutter - self.right_w(),
                        self.line_h,
                    ),
                    EXECUTION_LINE.get(),
                ));
            } else if caret_rows.contains(&line) && self.highlights_line() {
                // Through the gutter too (D-242), but not its hairline.
                let parts = [
                    Rect::new(bounds.x, y, (gutter - 1.0).max(0.0), self.line_h),
                    Rect::new(
                        bounds.x + gutter,
                        y,
                        bounds.w - gutter - self.right_w(),
                        self.line_h,
                    ),
                ];
                for r in parts {
                    cx.scene.quad(Quad::fill(r, theme::CURRENT_LINE.get()));
                }
            }

            // A diff's line backgrounds through the gutter (D-300), over the
            // caret line's highlight as they are in the text (D-301).
            if self.line_bgs_in_gutter {
                let gw = (gutter - 1.0).max(0.0);
                for (r, color) in &self.line_bgs {
                    if r.contains(&line) {
                        cx.scene.quad(Quad::fill(
                            Rect::new(bounds.x, y, gw, self.line_h),
                            color.get(),
                        ));
                    } else if r.is_empty() && (r.start == line || r.start == line + 1) {
                        let ly = if r.start == line { y } else { y + self.line_h } - 1.0;
                        cx.scene
                            .quad(Quad::fill(Rect::new(bounds.x, ly, gw, 2.0), color.get()));
                    }
                }
            }
            // Its blame annotation (D-156), first in the gutter.
            // In the line numbers' size, in the text's colour (D-475),
            // sliding in with the column and fading as it does (D-484).
            let alpha = self.annotation_alpha();
            // Its background (D-662): the hovered commit's lines lit, else
            // fainter the older the line.
            if alpha > 0.0 && self.annotation_w > 0.0 {
                let key = self.annotation_keys.get(line).copied().flatten();
                let hovered = self
                    .annotation_hover
                    .and_then(|(l, _)| self.annotation_keys.get(l).copied().flatten());
                let bg = if key.is_some() && key == hovered {
                    Some(theme::ANNOTATION_HOVER.with_alpha(alpha))
                } else {
                    self.annotation_ages
                        .get(line)
                        .copied()
                        .flatten()
                        .map(|age| {
                            theme::ANNOTATION_RECENT
                                .with_alpha(alpha * (1.0 - age.clamp(0.0, 1.0)) * 0.9)
                        })
                };
                if let Some(c) = bg {
                    cx.scene.quad(Quad::fill(
                        Rect::new(bounds.x, y, (self.annotation_w - 4.0).max(0.0), self.line_h),
                        c,
                    ));
                }
            }
            if alpha > 0.0
                && let Some(Some(label)) = self.annotations.as_ref().and_then(|a| a.get(line))
            {
                let style = self.number_style();
                let a = cx
                    .text
                    .shape_line(label, &[], theme::TEXT.with_alpha(alpha), &style, s);
                cx.scene.push_clip(Rect::new(
                    bounds.x,
                    y,
                    (self.annotation_w - 8.0).max(0.0),
                    self.line_h,
                ));
                let ay = ((y + (self.line_h - a.height / s) / 2.0) * s).round() / s;
                cx.text
                    .paint_line(cx.scene, &a, (self.annotation_text_x(), ay));
                cx.scene.pop_clip();
            }
            // A breakpoint, in place of its number, right-aligned to where
            // numbers end (D-242).
            let bp = self
                .breakpoints
                .iter()
                .find(|m| m.line == line)
                .map(|m| m.kind)
                // Where a dragged one would go (S22): its kind there.
                .or_else(|| {
                    let (from, to, _) = self.bp_drag?;
                    (to == line && from != line)
                        .then(|| {
                            self.breakpoints
                                .iter()
                                .find(|m| m.line == from)
                                .map(|m| m.kind)
                        })
                        .flatten()
                });
            let numbers_end = bounds.x + gutter - fold_w - self.number_right();
            let fade = self
                .dot_fades
                .iter()
                .find(|(l, _)| *l == line)
                .map_or(0.0, |f| f.1);
            if let Some(kind) = bp {
                let d = BREAKPOINT_DOT;
                let r = Rect::new(numbers_end - d, y + (self.line_h - d) / 2.0, d, d);
                let q = match kind {
                    BreakpointKind::Line => Quad::fill(r, BREAKPOINT.get()).rounded(d / 2.0),
                    BreakpointKind::Conditional => Quad::fill(r, BREAKPOINT.get())
                        .rounded(d / 2.0)
                        .border(2.0, theme::BREAKPOINT_BORDER.get()),
                    BreakpointKind::Log => Quad::fill(r, LOGPOINT.get()).rounded(3.0),
                    BreakpointKind::Disabled => Quad::fill(r, theme::GUTTER.get())
                        .rounded(d / 2.0)
                        .border(1.5, BREAKPOINT.get()),
                    BreakpointKind::Unverified => Quad::fill(r, theme::BREAKPOINT_UNVERIFIED.get())
                        .rounded(d / 2.0)
                        .border(1.5, BREAKPOINT.get()),
                    BreakpointKind::Muted => {
                        Quad::fill(r, theme::BREAKPOINT_MUTED.get()).rounded(d / 2.0)
                    }
                    BreakpointKind::MutedDisabled => Quad::fill(r, theme::GUTTER.get())
                        .rounded(d / 2.0)
                        .border(1.5, theme::BREAKPOINT_MUTED.get()),
                };
                cx.scene.quad(q);
            }
            // Line number, right-aligned in the gutter (on a wrapped line's
            // first row only), 2 px smaller than the text and lighter on
            // the caret's line; a breakpoint's dot instead, and while the
            // mouse is over it a faint dot fading in as the number fades
            // out (D-242).
            if self.gutter && self.visuals.line_numbers && sub == 0 && bp.is_none() {
                let current = caret_rows.contains(&line);
                let color = if current {
                    LINE_NUMBER_CURRENT
                } else {
                    theme::LINE_NUMBER
                };
                let style = self.number_style();
                let faded;
                let num = if fade > 0.0 {
                    faded = cx.text.shape_line(
                        &self.number_text(line),
                        &[],
                        color.with_alpha(1.0 - fade),
                        &style,
                        s,
                    );
                    &faded
                } else {
                    let number_text = self.number_text(line);
                    self.numbers.entry((line, current)).or_insert_with(|| {
                        cx.text
                            .shape_line(&number_text, &[], color.get(), &style, s)
                    })
                };
                let nx = numbers_end - num.width / s;
                let ny = ((y + (self.line_h - num.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, num, (nx, ny));
                if fade > 0.0 {
                    // Growing as it comes, translucent: a dot to click.
                    let d = BREAKPOINT_DOT * (0.6 + 0.4 * fade);
                    let r = Rect::new(
                        numbers_end - (BREAKPOINT_DOT + d) / 2.0,
                        y + (self.line_h - d) / 2.0,
                        d,
                        d,
                    );
                    cx.scene
                        .quad(Quad::fill(r, BREAKPOINT.with_alpha(0.55 * fade)).rounded(d / 2.0));
                }
            }
            // Its coverage (S14): a bar left of the change column.
            if let Some((c, _)) = self.coverage.get(&line).filter(|_| sub == 0) {
                let color = match c {
                    Coverage::Full => theme::COVERAGE_FULL,
                    Coverage::Partial => theme::COVERAGE_PARTIAL,
                    Coverage::None => theme::COVERAGE_NONE,
                };
                cx.scene.quad(Quad::fill(
                    Rect::new(self.coverage_x(), y, CHANGE_W, self.line_h),
                    color.get(),
                ));
            }
            // The caret's variable's lifetime (S23): in the coverage
            // column (where no coverage is shown), solid while it's in
            // use, faint until it's dropped, rounded at its ends.
            if let Some(l) = &self.lifetime
                && self.gutter
                && (*l.used.start()..=l.held_to).contains(&line)
                && !self.coverage.contains_key(&line)
            {
                let x = self.coverage_x() + 0.5;
                let color = if line <= *l.used.end() {
                    theme::VARIABLE_LIFETIME.get()
                } else {
                    theme::VARIABLE_LIFETIME.with_alpha(0.35)
                };
                let first = line == *l.used.start() && sub == 0;
                let last = line == l.held_to;
                let (top, bottom) = (if first { 3.0 } else { 0.0 }, if last { 3.0 } else { 0.0 });
                let bar = Rect::new(x, y + top, 2.0, self.line_h - top - bottom);
                cx.scene
                    .quad(Quad::fill(bar, color).rounded(if first || last { 1.0 } else { 0.0 }));
            }
            // Its change marker (D-152): a bar in the gutter's last column.
            for c in self.changes.iter().filter(|c| c.lines.contains(&line)) {
                let r = self.change_rect(c);
                let color = match c.kind {
                    _ if c.whitespace => theme::CHANGE_WHITESPACE,
                    ChangeKind::Added => CHANGE_ADDED,
                    _ => CHANGE_MODIFIED,
                };
                let bar = Rect::new(r.x, y, r.w, self.line_h);
                if c.staged {
                    // Hollow: its outline, open between its own rows.
                    let px = 1.0 / s;
                    let first = line == c.lines.start;
                    let last = line + 1 == c.lines.end;
                    let col = color.get();
                    cx.scene
                        .quad(Quad::fill(Rect::new(bar.x, bar.y, px, bar.h), col));
                    cx.scene.quad(Quad::fill(
                        Rect::new(bar.x + bar.w - px, bar.y, px, bar.h),
                        col,
                    ));
                    if first {
                        cx.scene
                            .quad(Quad::fill(Rect::new(bar.x, bar.y, bar.w, px), col));
                    }
                    if last {
                        cx.scene.quad(Quad::fill(
                            Rect::new(bar.x, bar.y + bar.h - px, bar.w, px),
                            col,
                        ));
                    }
                } else {
                    cx.scene.quad(Quad::fill(bar, color.get()));
                }
            }
            for c in self.changes.iter().filter(|c| {
                c.lines.is_empty() && (c.lines.start == line || c.lines.start == line + 1)
            }) {
                let r = self.change_rect(c);
                if c.staged {
                    cx.scene.quad(
                        Quad::fill(r, Color::TRANSPARENT)
                            .rounded(1.0)
                            .border(1.0 / s, CHANGE_DELETED.get()),
                    );
                } else {
                    cx.scene
                        .quad(Quad::fill(r, CHANGE_DELETED.get()).rounded(1.0));
                }
            }
            // A fold marker: a collapsed fold's always, a block's while the
            // mouse is over the gutter (D-212).
            let fold = if fold_w == 0.0 {
                None
            } else if collapsed_at.contains_key(&line) {
                Some(oxide_ui::icons::chevron_right())
            } else if block_starts.contains(&line) {
                Some(oxide_ui::icons::chevron_down())
            } else {
                None
            };
            if let Some(icon) = fold {
                let r = self.fold_rect(line);
                if !collapsed_at.contains_key(&line) {
                    self.fold_markers_drawn.push(r);
                }
                let at = (
                    ((r.x + (r.w - 12.0) / 2.0) * s).round() / s,
                    ((r.y + (r.h - 12.0) / 2.0) * s).round() / s,
                );
                // A block's fades with the gutter hover; a collapsed one's
                // stays (D-242).
                let opacity = if collapsed_at.contains_key(&line) {
                    1.0
                } else {
                    self.fold_opacity()
                };
                cx.text.paint_icon(cx.scene, icon, at, 12.0, opacity);
            }
            // A gutter icon (a run marker), after the number.
            // A bookmark (D-251), where there's no run marker.
            if sub == 0
                && let Some(&(_, mnemonic)) = self.bookmarks.iter().find(|b| b.0 == line)
                && !self.markers.iter().any(|(l, _)| *l == line)
            {
                let r = self.marker_rect(line);
                let at = ((r.x * s).round() / s, (r.y * s).round() / s);
                match mnemonic {
                    // A mnemonic (D-905): its character in a tag, as
                    // IntelliJ's gutter shows it.
                    Some(c) => {
                        let tag = Rect::new(at.0, at.1, 14.0, 14.0);
                        cx.scene.quad(
                            oxide_render::Quad::fill(tag, oxide_ui::theme::BOOKMARK_MNEMONIC.get())
                                .rounded(3.0)
                                .border(1.0, oxide_ui::theme::BOOKMARK_MNEMONIC_BORDER.get()),
                        );
                        let label = cx.text.shape_line(
                            &c.to_string(),
                            &[],
                            oxide_ui::theme::UI_TEXT.get(),
                            &oxide_ui::kit::widgets::ui_style(10.0),
                            s,
                        );
                        let lx = ((tag.x + (14.0 - label.width / s) / 2.0) * s).round() / s;
                        let ly = ((tag.y + (14.0 - label.height / s) / 2.0) * s).round() / s;
                        cx.text.paint_line(cx.scene, &label, (lx, ly));
                    }
                    None => {
                        cx.text
                            .paint_icon(cx.scene, oxide_ui::icons::bookmark(), at, 14.0, 1.0)
                    }
                }
            }
            let icons: Vec<(usize, oxide_render::Icon)> = self
                .placed_markers()
                .filter(|(l, ..)| *l == line)
                .map(|(_, i, icon)| (i, icon.clone()))
                .collect();
            for (i, icon) in icons {
                let r = self.marker_rect_at(line, i);
                let at = ((r.x * s).round() / s, (r.y * s).round() / s);
                cx.text.paint_icon(cx.scene, &icon, at, 14.0, 1.0);
                // The keyboard's icon (S21: Focus Gutter), as a focused
                // control's border (D-276).
                if self.gutter_focus == Some((line, i)) {
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0),
                            Color::TRANSPARENT,
                        )
                        .rounded(3.0)
                        .border(2.0, theme::FOCUS_RING.get()),
                    );
                }
            }

            cx.scene.push_clip(text_clip);
            // The right margin (D-589): its column, unshifted by wraps.
            if let Some(col) = self.visuals.right_margin {
                let x = ((text_x + col as f32 * self.char_w) * s).round() / s;
                cx.scene.quad(Quad::fill(
                    Rect::new(x, y, (1.0 / s).max(1.0), self.line_h),
                    theme::EDITOR_RIGHT_MARGIN.get(),
                ));
            }
            // A separator over a function (D-589), on its first row (or
            // over the hints above it, `draw_hints`).
            if sub == 0
                && line > 0
                && self.separators.binary_search(&line).is_ok()
                && !self.has_hint_row(line)
            {
                cx.scene.quad(Quad::fill(
                    Rect::new(text_clip.x, y, text_clip.w, (1.0 / s).max(1.0)),
                    theme::EDITOR_SEPARATOR.get(),
                ));
            }
            let line_start = self.buffer.rope().line_to_char(line);
            let line_len = self.buffer.line_len(line);
            // Hints spliced in (none while composing on the caret line).
            let disp = if self.preedit.is_some() && line == caret_line {
                inlay::Display::default()
            } else {
                self.display(line)
            };
            let shaped_plain = self.shaped(cx, line, &disp);
            // Buffer bytes → where they're drawn (unchanged without hints).
            let tp = |b: usize| disp.text_pos(b);
            let ep = |b: usize| disp.end_pos(b);
            let cp = |b: usize| disp.caret_pos(b);
            // A wrapped line's row (D-217): the line shifted left to this
            // row's first column, later rows indented, clipped to the row's
            // columns. Everything below draws against `text_x` as usual.
            let segment = self.wrap_segment(line, sub);
            let text_x = match segment {
                Some((start, end, indent, last)) => {
                    let byte = |c: usize| tp(self.buffer.line_col_to_byte(line, c));
                    // The first row from the display line's start: what's
                    // inserted before its first char (a table row's
                    // marker, D-1092) shows too.
                    let seg_x = if sub == 0 {
                        0.0
                    } else {
                        shaped_plain.x_for_byte(byte(start)) / s
                    };
                    let left = text_x + indent as f32 * self.char_w;
                    let right = if last {
                        text_clip.x + text_clip.w
                    } else {
                        left + shaped_plain.x_for_byte(byte(end)) / s - seg_x
                    };
                    let from = if sub == 0 { text_clip.x } else { left };
                    cx.scene.pop_clip();
                    cx.scene.push_clip(
                        Rect::new(from, y, (right - from).max(0.0), self.line_h)
                            .intersect(&text_clip),
                    );
                    left - seg_x
                }
                None => text_x,
            };
            // Whether char column `c` is drawn on this row.
            let on_row = |c: usize| match segment {
                Some((start, end, _, last)) => c >= start && (c < end || last && c == end),
                None => true,
            };

            // A diff's backgrounds (D-153), under everything else.
            for (r, color) in &self.line_bgs {
                if r.contains(&line) {
                    cx.scene.quad(Quad::fill(
                        Rect::new(text_clip.x, y, text_clip.w, self.line_h),
                        color.get(),
                    ));
                } else if r.is_empty() && (r.start == line || r.start == line + 1) {
                    let ly = if r.start == line { y } else { y + self.line_h } - 1.0;
                    cx.scene.quad(Quad::fill(
                        Rect::new(text_clip.x, ly, text_clip.w, 2.0),
                        color.get(),
                    ));
                }
            }
            for (r, color) in &self.char_bgs {
                let line_end = line_start + line_len;
                if r.end <= line_start || r.start > line_end {
                    continue;
                }
                let c0 = r.start.saturating_sub(line_start).min(line_len);
                let c1 = r.end.saturating_sub(line_start).min(line_len);
                let x0 = shaped_plain.x_for_byte(tp(self.buffer.line_col_to_byte(line, c0))) / s;
                let x1 = shaped_plain.x_for_byte(ep(self.buffer.line_col_to_byte(line, c1))) / s;
                cx.scene.quad(Quad::fill(
                    Rect::new(text_x + x0, y, (x1 - x0).max(1.0), self.line_h),
                    color.get(),
                ));
            }

            // Whitespace (D-589): a dot for each space, a line for a tab.
            if self.visuals.whitespace {
                let text = self.buffer.line(line);
                let color = theme::EDITOR_WHITESPACE.get();
                for (c, ch) in text.chars().enumerate() {
                    if (ch != ' ' && ch != '\t') || !on_row(c) {
                        continue;
                    }
                    let b = self.buffer.line_col_to_byte(line, c);
                    let x0 = text_x + shaped_plain.x_for_byte(tp(b)) / s;
                    let x1 = text_x + shaped_plain.x_for_byte(ep(b + 1)) / s;
                    let mid = y + self.line_h / 2.0;
                    let r = if ch == ' ' {
                        let d = 2.0;
                        Rect::new((x0 + x1 - d) / 2.0, mid - d / 2.0, d, d)
                    } else {
                        Rect::new(x0 + 2.0, mid - 0.5, (x1 - x0 - 4.0).max(1.0), 1.0)
                    };
                    cx.scene.quad(Quad::fill(r, color).rounded(1.0));
                }
            }

            // Uses of the symbol at the caret (D-586), under find matches.
            if !self.usages.is_empty() {
                let line_end = line_start + line_len;
                let from = self.usages.partition_point(|(r, _)| r.end < line_start);
                for (r, write) in self.usages[from..]
                    .iter()
                    .take_while(|(r, _)| r.start <= line_end)
                {
                    let c0 = r.start.saturating_sub(line_start).min(line_len);
                    let c1 = r.end.saturating_sub(line_start).min(line_len);
                    let x0 =
                        shaped_plain.x_for_byte(tp(self.buffer.line_col_to_byte(line, c0))) / s;
                    let x1 =
                        shaped_plain.x_for_byte(ep(self.buffer.line_col_to_byte(line, c1))) / s;
                    let color = if *write {
                        theme::EDITOR_USAGE_WRITE.get()
                    } else {
                        theme::EDITOR_USAGE.get()
                    };
                    cx.scene.quad(Quad::fill(
                        Rect::new(text_x + x0, y, (x1 - x0).max(1.0), self.line_h),
                        color,
                    ));
                }
            }

            // An error's related places (S21), under the text, and the
            // bracket joining them in the margin.
            if let Some((first, last)) = self.related_lines(&self.related)
                && (first..=last).contains(&line)
            {
                let color = theme::EDITOR_RELATED_TEXT.get();
                let bx = self.bounds.x + self.gutter_width() + 2.0;
                let top = if line == first && sub == 0 {
                    y + self.line_h / 2.0
                } else {
                    y
                };
                let bottom = if line == last && segment.is_none_or(|(.., l)| l) {
                    y + self.line_h / 2.0
                } else {
                    y + self.line_h
                };
                cx.scene.quad(Quad::fill(
                    Rect::new(bx, top, 1.5, (bottom - top).max(1.0)),
                    color,
                ));
                let line_end = line_start + line_len;
                for m in self
                    .related
                    .iter()
                    .filter(|m| m.range.start <= line_end && m.range.end >= line_start)
                {
                    if sub == 0 && self.buffer.char_to_line_col(m.range.start).0 == line {
                        cx.scene.quad(Quad::fill(
                            Rect::new(bx, y + self.line_h / 2.0 - 0.75, 4.5, 1.5),
                            color,
                        ));
                    }
                    let c0 = m.range.start.saturating_sub(line_start).min(line_len);
                    let c1 = m.range.end.saturating_sub(line_start).min(line_len);
                    let x0 =
                        shaped_plain.x_for_byte(tp(self.buffer.line_col_to_byte(line, c0))) / s;
                    let x1 =
                        shaped_plain.x_for_byte(ep(self.buffer.line_col_to_byte(line, c1))) / s;
                    let mut q = Quad::fill(
                        Rect::new(text_x + x0, y + 1.0, (x1 - x0).max(2.0), self.line_h - 2.0),
                        theme::EDITOR_RELATED.get(),
                    )
                    .rounded(2.0);
                    if m.primary {
                        q = q.border(1.0, color);
                    }
                    cx.scene.quad(q);
                }
            }

            // Find matches, under the selection and text.
            if !self.search.is_empty() {
                let line_end = line_start + line_len;
                let from = self.search.partition_point(|r| r.end < line_start);
                for r in self.search[from..]
                    .iter()
                    .take_while(|r| r.start <= line_end)
                {
                    let c0 = r.start.saturating_sub(line_start).min(line_len);
                    let c1 = r.end.saturating_sub(line_start).min(line_len);
                    let x0 =
                        shaped_plain.x_for_byte(tp(self.buffer.line_col_to_byte(line, c0))) / s;
                    let x1 =
                        shaped_plain.x_for_byte(ep(self.buffer.line_col_to_byte(line, c1))) / s;
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(text_x + x0, y + 1.0, (x1 - x0).max(2.0), self.line_h - 2.0),
                            theme::SEARCH_MATCH.get(),
                        )
                        .rounded(2.0),
                    );
                }
            }

            // Selections, rounded where the outline turns outwards
            // (D-245): a corner the row above or below doesn't cover.
            let near = |r: Option<usize>, i: usize| {
                r.and_then(|r| sel_spans.get(&r))
                    .and_then(|v| v.iter().find(|t| t.0 == i))
                    .map(|t| (t.1, t.2))
            };
            for &(i, x0, x1) in sel_spans.get(&row).into_iter().flatten() {
                let (above, below) = (near(row.checked_sub(1), i), near(Some(row + 1), i));
                let color = if focused {
                    theme::SELECTION
                } else {
                    theme::EDITOR_SELECTION_INACTIVE
                };
                let r = Rect::new(x0, y, x1 - x0, self.line_h);
                fill_selection(
                    cx.scene,
                    r,
                    selection_corners((x0, x1), above, below),
                    color.get(),
                    s,
                );
                // Inward corners filleted too (D-246): a ring whose inner
                // edge is the fillet's arc, clipped to the corner's square.
                for (square, (cx_, cy), radius) in selection_fillets(r, above, below) {
                    let ring = Rect::new(
                        cx_ - 2.0 * radius,
                        cy - 2.0 * radius,
                        4.0 * radius,
                        4.0 * radius,
                    );
                    cx.scene.quad(
                        Quad::fill(ring, Color::TRANSPARENT)
                            .rounded(2.0 * radius)
                            .border(radius, color.get())
                            .clip(square),
                    );
                }
            }

            // Text (with the IME preedit spliced in on the caret line).
            let preedit_here = self.preedit.clone().filter(|_| line == caret_line);
            let shaped = match &preedit_here {
                Some(p) => {
                    let mut text = self.buffer.line(line);
                    let at = self.buffer.line_col_to_byte(line, caret_col);
                    text.insert_str(at, &p.text);
                    let spans = (self.highlight)(&text);
                    cx.text
                        .shape_line(&text, &spans, theme::CODE.get(), &self.style, s)
                }
                None => shaped_plain,
            };
            // A table row's marker (D-1092, D-1095), on its first row, as
            // IntelliJ's: the row's piece of a bar down the table (the
            // hovered one blue), rounded at the table's ends, with a dot
            // where rows meet (half in each row's own rect, so a row
            // repaints alone).
            if sub == 0
                && let Some(laid) = tables.as_ref()
                && let Some(r) = self.row_marker_rect(laid, line)
                && let Some((t, ri)) = laid.row_at(line)
            {
                let hovered = self.table_hover == Some((t.first_line, table::TableMarker::Row(ri)));
                let color = if hovered {
                    theme::TABLE_MARKER_HOVER.get()
                } else {
                    theme::TABLE_MARKER.get()
                };
                let half = table::BAR / 2.0;
                let bx = self.row_bar_x(r, s);
                let (first, last) = (ri == 0, ri + 1 == t.rows.len());
                let top = if first { r.y + half } else { r.y };
                let bottom = if last { r.y + r.h - half } else { r.y + r.h };
                cx.scene.quad(Quad::fill(
                    Rect::new(bx, top, table::BAR, bottom - top),
                    color,
                ));
                cx.scene.push_clip(r);
                for (y, end) in [(r.y, first), (r.y + r.h, last)] {
                    // An end: the bar's own colour, rounding it off.
                    let (cy, c) = if end {
                        (
                            if first && y == r.y {
                                y + half
                            } else {
                                y - half
                            },
                            color,
                        )
                    } else {
                        (y, theme::TABLE_MARKER.get())
                    };
                    cx.scene.quad(
                        Quad::fill(Rect::new(bx, cy - half, table::BAR, table::BAR), c)
                            .rounded(half),
                    );
                }
                cx.scene.pop_clip();
            }
            // Hint backgrounds, under their text.
            for (r, i) in disp.label_ranges() {
                let x0 = text_x + shaped.x_for_byte(r.start) / s;
                let x1 = text_x + shaped.x_for_byte(r.end) / s;
                // A special character's chip within its own cells, apart
                // from a neighbour's (S23); a hint's padded out.
                let pad = if i.chip > 0 { -1.0 } else { 2.0 };
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(x0 - pad, y + 2.0, x1 - x0 + 2.0 * pad, self.line_h - 4.0),
                        inlay::HINT_BG.get(),
                    )
                    .rounded(3.0),
                );
            }
            // A collapsed fold (D-212, D-216): its first line up to its
            // opening delimiter, then one chip holding the delimiters and
            // three dots, as RustRover's `{...}`. A click there opens it.
            let fold = collapsed_at
                .get(&line)
                .map(|&last| self.fold_delimiters(line, last));
            match &fold {
                Some((Some((byte, _)), _)) => {
                    let cut = text_x + shaped.x_for_byte(tp(*byte)) / s;
                    cx.scene.push_clip(Rect::new(
                        text_clip.x,
                        y,
                        (cut - text_clip.x).max(0.0),
                        self.line_h,
                    ));
                    cx.text.paint_line(cx.scene, &shaped, (text_x, y));
                    cx.scene.pop_clip();
                }
                _ => {
                    let words = if self.arriving.is_empty() || preedit_here.is_some() {
                        Vec::new()
                    } else {
                        self.arriving_on(line_start..line_start + line_len, now)
                    };
                    if words.is_empty() {
                        cx.text.paint_line(cx.scene, &shaped, (text_x, y));
                    } else {
                        let x =
                            |c: usize| shaped.x_for_byte(tp(self.buffer.line_col_to_byte(line, c)));
                        arriving_rows.push(ArrivingRow {
                            at: (text_x, y),
                            shown: match segment {
                                Some((from, to, _, last)) => {
                                    (if sub == 0 { 0.0 } else { x(from) })..(if last {
                                        f32::MAX
                                    } else {
                                        x(to)
                                    })
                                }
                                None => 0.0..f32::MAX,
                            },
                            words: words
                                .into_iter()
                                .map(|(r, opacity, blur)| {
                                    let span = x(r.start - line_start)..x(r.end - line_start);
                                    (span, opacity, blur)
                                })
                                .collect(),
                            line: shaped.clone(),
                        });
                    }
                }
            }
            // Where the line ends on screen: its text, or a fold's chip
            // after it; what's drawn after the line goes past it.
            let mut end_x = text_x + shaped.width / s;
            if let Some((open, close)) = fold {
                let x0 = match open {
                    Some((byte, _)) => text_x + shaped.x_for_byte(tp(byte)) / s,
                    None => text_x + shaped.width / s + 4.0,
                };
                let label = format!(
                    "{}...{}",
                    open.map(|(_, c)| c.to_string()).unwrap_or_default(),
                    close.unwrap_or_default()
                );
                // An error inside it (S23, IntelliJ's): the chip in the
                // error's colour, outlined.
                let last = collapsed_at.get(&line).copied().unwrap_or(line);
                let error = self
                    .diagnostics
                    .iter()
                    .any(|d| (d.error || d.runtime) && d.line > line && d.line <= last);
                let text_color = if error {
                    ERROR.get()
                } else {
                    inlay::HINT_TEXT.get()
                };
                let chip = cx.text.shape_line(&label, &[], text_color, &self.style, s);
                let w = chip.width / s + 6.0;
                let mut bg = Quad::fill(
                    Rect::new(x0 - 1.0, y + 2.0, w, self.line_h - 4.0),
                    inlay::HINT_BG.get(),
                )
                .rounded(3.0);
                if error {
                    bg = bg.border(1.0, ERROR.get());
                }
                cx.scene.quad(bg);
                cx.text.paint_line(cx.scene, &chip, (x0 + 2.0, y));
                end_x = end_x.max(x0 - 1.0 + w);
            }
            // Debug values at the end of the line (D-167), in parts (S22):
            // changed ones in their colour, each one's place kept.
            if let Some(v) = self.debug_parts.iter().find(|v| v.line == line) {
                let mut x = end_x + 3.0 * self.char_w;
                for (i, p) in v.parts.iter().enumerate() {
                    if i > 0 {
                        x += VALUE_GAP.len() as f32 * self.char_w;
                    }
                    let color = if p.changed {
                        DEBUG_VALUE_CHANGED.get()
                    } else {
                        DEBUG_VALUE.get()
                    };
                    let style = SpanStyle {
                        color,
                        italic: true,
                        bold: p.changed,
                        ..Default::default()
                    };
                    let shaped_v = cx.text.shape_line_styled(
                        &p.text,
                        &[(0..p.text.len(), style)],
                        color,
                        &self.style,
                        s,
                    );
                    cx.text.paint_line(cx.scene, &shaped_v, (x, y));
                    x += shaped_v.width / s;
                }
            }
            // The caret line's problem or blame after it (D-598, D-1152),
            // after any debug value.
            if let Some((msg, color, blame)) = self.after_caret_text(line) {
                let after = self
                    .debug_values
                    .iter()
                    .find(|(l, _)| *l == line)
                    .map_or(0.0, |(_, v)| (v.chars().count() as f32 + 3.0) * self.char_w);
                let style = SpanStyle {
                    color,
                    italic: blame,
                    ..Default::default()
                };
                let shaped_m =
                    cx.text
                        .shape_line_styled(msg, &[(0..msg.len(), style)], color, &self.style, s);
                let x = end_x + after + 3.0 * self.char_w;
                cx.text.paint_line(cx.scene, &shaped_m, (x, y));
                // Where the blame is, for the mouse over it.
                if blame {
                    let base = self.text_x();
                    let span = (row, x - base, x + shaped_m.width / s - base);
                    self.caret_blame_span = Some(span);
                }
            }
            // The labels of the related places on this line (S21), after
            // the debug value and the problem.
            if !self.related.is_empty() && sub == 0 {
                let labels: Vec<&str> = self
                    .related
                    .iter()
                    .filter(|m| {
                        !m.label.is_empty() && self.buffer.char_to_line_col(m.range.start).0 == line
                    })
                    .map(|m| m.label.as_str())
                    .collect();
                if !labels.is_empty() {
                    let chars = |t: &str| t.chars().count() as f32 + 3.0;
                    let after = self
                        .debug_values
                        .iter()
                        .find(|(l, _)| *l == line)
                        .map_or(0.0, |(_, v)| chars(v))
                        + self.after_caret_text(line).map_or(0.0, |(t, ..)| chars(t));
                    let text = format!("← {}", labels.join(" · "));
                    let style = SpanStyle {
                        color: theme::EDITOR_RELATED_TEXT.get(),
                        italic: true,
                        ..Default::default()
                    };
                    let shaped_l = cx.text.shape_line_styled(
                        &text,
                        &[(0..text.len(), style)],
                        theme::EDITOR_RELATED_TEXT.get(),
                        &self.style,
                        s,
                    );
                    cx.text.paint_line(
                        cx.scene,
                        &shaped_l,
                        (end_x + (after + 3.0) * self.char_w, y),
                    );
                }
            }
            // The placeholder, while there's no text (D-154).
            if line == 0
                && self.buffer.len_chars() == 0
                && self.preedit.is_none()
                && let Some(p) = &self.placeholder
            {
                let hint = cx
                    .text
                    .shape_line(p, &[], theme::TEXT_MUTED.get(), &self.style, s);
                cx.text.paint_line(cx.scene, &hint, (text_x, y));
            }

            // Snippet tab stops: outlined, the current one brighter.
            {
                for (r, current) in self.snippet_stops() {
                    let (l0, c0) = self.buffer.char_to_line_col(r.start);
                    let (l1, c1) = self.buffer.char_to_line_col(r.end);
                    if l0 != line || l1 != line {
                        continue; // one line each
                    }
                    let x0 =
                        text_x + shaped.x_for_byte(tp(self.buffer.line_col_to_byte(line, c0))) / s;
                    let x1 =
                        text_x + shaped.x_for_byte(ep(self.buffer.line_col_to_byte(line, c1))) / s;
                    let color = if current {
                        SNIPPET_CURRENT
                    } else {
                        SNIPPET_STOP
                    };
                    cx.scene.quad(
                        Quad::fill(
                            Rect::new(
                                x0 - 1.0,
                                y + 1.0,
                                (x1 - x0).max(2.0) + 2.0,
                                self.line_h - 2.0,
                            ),
                            Color::rgba(0.0, 0.0, 0.0, 0.0),
                        )
                        .rounded(2.0)
                        .border(1.0, color.get()),
                    );
                }
            }

            // ⌘ over a word: a link underline.
            if let Some((l, r)) = &self.link
                && *l == line
            {
                let x0 = text_x + shaped.x_for_byte(tp(r.start)) / s;
                let x1 = text_x + shaped.x_for_byte(ep(r.end)) / s;
                let y = ((y + shaped.baseline / s + 2.0) * s).round() / s;
                cx.scene.quad(Quad::fill(
                    Rect::new(x0, y, x1 - x0, (1.0 / s).max(1.0)),
                    LINK.get(),
                ));
            }

            // Diagnostics: wavy underline under the byte range.
            let text_len = self.buffer.line(line).len();
            for (i, d) in self
                .diagnostics
                .iter()
                .enumerate()
                .filter(|(_, d)| d.line == line)
            {
                let b0 = d.start.min(text_len);
                let b1 = d.end.min(text_len).max(b0);
                let x0 = text_x + shaped.x_for_byte(tp(b0)) / s;
                let x1 = (text_x + shaped.x_for_byte(ep(b1)) / s).max(x0 + self.char_w);
                if d.runtime {
                    dotted(cx, x0, x1, y + self.line_h - 3.0);
                } else {
                    let (color, effect) = d.underline();
                    underline(cx, effect, color, x0, x1, y + self.line_h - 3.0);
                }
                self.diag_hitboxes
                    .push((Rect::new(x0, y, x1 - x0, self.line_h), i));
            }

            // Caret and preedit underline.
            if line == caret_line && on_row(caret_col) {
                let byte = self.buffer.line_col_to_byte(line, caret_col);
                let caret_byte = match &preedit_here {
                    Some(p) => {
                        let len = p.text.len();
                        let x0 = text_x + shaped.x_for_byte(byte) / s;
                        let x1 = text_x + shaped.x_for_byte(byte + len) / s;
                        cx.scene.quad(Quad::fill(
                            Rect::new(x0, y + self.line_h - 3.0, x1 - x0, 1.0),
                            theme::TEXT.get(),
                        ));
                        byte + p.cursor.map_or(len, |(_, e)| e)
                    }
                    None => cp(byte),
                };
                let mut cxp = text_x + shaped.x_for_byte(caret_byte) / s;
                // In virtual space, past the line's end (D-213).
                if let Some(vc) = self.buffer.virtual_col()
                    && caret_col == self.buffer.line_len(line)
                    && caret_col < vc
                {
                    cxp += (vc - caret_col) as f32 * self.char_w;
                }
                self.caret_rect = Rect::new(cxp, y + 2.0, 2.0, self.line_h - 4.0);
                primary_caret = Some(self.caret_rect);
            }
            // The other carets on this line, blinking with the primary.
            for c in carets.iter().filter(|c| c.head != primary) {
                let (l, col) = self.buffer.char_to_line_col(c.head);
                if l != line || !on_row(col) {
                    continue;
                }
                let byte = cp(self.buffer.line_col_to_byte(line, col));
                let mut x = text_x + shaped.x_for_byte(byte) / s;
                if let Some(vc) = self.buffer.virtual_col()
                    && c.is_empty()
                    && col == self.buffer.line_len(line)
                    && col < vc
                {
                    x += (vc - col) as f32 * self.char_w;
                }
                extra_carets.push(Rect::new(x, y + 2.0, 2.0, self.line_h - 4.0));
            }
            cx.scene.pop_clip();
        }
        if focused {
            cx.scene.push_clip(text_clip);
            // After every row, so they're above the text (and later rows'
            // backgrounds aren't). Each phase change repaints only the
            // carets, and at rest nothing (ADR 0030).
            for r in primary_caret.iter().chain(&extra_carets) {
                cx.caret(*r, theme::CARET.get(), blink);
            }
            cx.scene.pop_clip();
        }

        self.draw_arriving(cx, arriving_rows, text_clip, now);

        self.draw_sticky(cx);

        // The horizontal scrollbar, over the bottom of the text (D-187).
        if let Some(row) = self.h_bar_row() {
            let g = self.h_geometry();
            self.bars.draw(cx.scene, &g);
            // Repaint its row when it hides (D-192).
            if let Some(at) = self.bars.h_hides_at(&g) {
                cx.set_needs_display_in_at(row, at);
            }
        }

        // Right edge: its own column with error stripe + scrollbar.
        let track = self.track_rect();
        if self.minimap {
            self.draw_minimap(cx);
        }
        cx.scene.quad(Quad::fill(track, theme::BG.get()));
        // Marks over lines (a diff's changes, D-297), under the errors'.
        for (lines, color) in &self.stripe_marks {
            let a = self.stripe_mark(lines.start);
            let b = self.stripe_mark(lines.end.max(lines.start + 1) - 1);
            let h = (b.y + b.h - a.y).max(3.0);
            cx.scene.quad(Quad::fill(
                Rect::new(track.x + 2.0, a.y + 1.0, 9.0, h - 1.0),
                color.get(),
            ));
        }
        // Errors over warnings, drawn last.
        let mut marks: Vec<&EditorDiagnostic> = self.diagnostics.iter().collect();
        marks.sort_by_key(|d| d.error || d.runtime);
        for d in marks {
            let m = self.stripe_mark(d.line);
            let color = if d.runtime {
                theme::EDITOR_RUNTIME_ERROR_STRIPE.get()
            } else {
                match d.stripe() {
                    Some(c) => c,
                    None => continue,
                }
            };
            cx.scene.quad(Quad::fill(
                Rect::new(track.x + 3.0, m.y + 1.0, 7.0, 3.0),
                color,
            ));
        }
        if self.shows_thumb() {
            let (thumb_y, thumb_h) = self.thumb(track);
            cx.scene.quad(
                Quad::fill(
                    Rect::new(track.x + 3.0, thumb_y, 7.0, thumb_h),
                    SCROLLBAR.get(),
                )
                .rounded(3.5),
            );
        }

        // The problems widget and a stripe mark's message (D-590), over
        // the text on a layer of their own.
        // Where a dragged selection would go (S22).
        if let Some(r) = self.drop_caret_rect() {
            cx.scene.quad(Quad::fill(r, theme::CARET.get()));
        }
        self.draw_problems_widget(cx);
        self.draw_floating(cx);
        // The lens over the scrollbar (S23).
        self.draw_lens(cx);
        if let (Some(i), Some(t)) = (self.stripe_hover, self.stripe_tip) {
            cx.scene.push_layer();
            let style = oxide_ui::kit::widgets::ui_style(12.0);
            let msg = self.diagnostics.get(i).map_or("", |d| d.message.as_str());
            let line = cx.text.shape_line(msg, &[], theme::TEXT.get(), &style, s);
            cx.scene.quad(
                Quad::fill(t, theme::POPUP.get())
                    .rounded(5.0)
                    .border(1.0, theme::BORDER.get()),
            );
            cx.scene.push_clip(t);
            let y = t.y + (t.h - line.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &line, (t.x + 10.0, y));
            cx.scene.pop_clip();
        }

        // Hover tooltip for a diagnostic, on its own layer.
        self.hover = self.hover_now();
        if let Some(i) = self.hover
            && let Some((r, _)) = self.diag_hitboxes.iter().find(|(_, j)| *j == i).copied()
        {
            cx.scene.push_layer();
            let message = &self.diagnostics[i].message;
            let line = cx
                .text
                .shape_line(message, &[], theme::TEXT.get(), &self.style, s);
            let rect = Rect::new(
                r.x,
                r.y + self.line_h + 4.0,
                line.width / s + 20.0,
                self.line_h + 12.0,
            );
            cx.scene.quad(
                Quad::fill(rect, theme::EDITOR_POPUP_SHADOW.get())
                    .rounded(6.0)
                    .blur(10.0),
            );
            cx.scene.quad(
                Quad::fill(rect, theme::POPUP.get())
                    .rounded(6.0)
                    .border(1.0, theme::BORDER.get()),
            );
            cx.text
                .paint_line(cx.scene, &line, (rect.x + 10.0, rect.y + 6.0));
            // Including the shadow, so erasing it later is exact.
            self.tooltip_rect = Some(Rect::new(
                rect.x - 12.0,
                rect.y - 12.0,
                rect.w + 24.0,
                rect.h + 24.0,
            ));
        } else {
            self.tooltip_rect = None;
        }

        // Bound the shaping caches.
        if self.lines.len() > 4096 {
            self.lines.clear();
        }
        if self.numbers.len() > 4096 {
            self.numbers.clear();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        // Text changed through another view since our last frame (or by
        // an edit made for us): repaint it all before this event's own
        // damage is worked out.
        self.buffer.catch_up();
        if self.buffer.take_dirty().is_some() {
            self.line_spans.clear();
            cx.set_needs_display();
        }
        self.sync_wrap();
        let before = self.state();
        let edited_line = before.caret_line;
        let folds = self.fold_generation;
        // A click leaves the gutter's keyboard focus (S21).
        if matches!(event, Event::MouseDown { .. }) && self.gutter_focus.take().is_some() {
            cx.set_needs_display();
        }
        let handled = match event {
            // Typing is the owner's in a read-only editor.
            Event::Ime(_) | Event::KeyDown(_) if self.read_only => false,
            Event::Ime(ime) => {
                self.blink_epoch = Instant::now();
                match ime {
                    Ime::Preedit(text, cursor) => {
                        if !text.is_empty() && !self.buffer.sel.is_empty() {
                            self.buffer.insert("");
                        }
                        self.preedit = (!text.is_empty()).then(|| Preedit {
                            text: text.clone(),
                            cursor: *cursor,
                        });
                    }
                    Ime::Commit(text) if self.holds_space(text) => {
                        self.preedit = None;
                    }
                    Ime::Commit(text) => {
                        self.preedit = None;
                        // One character pairs as typed does (a dead key's
                        // quote, D-583); longer text goes in as it is.
                        self.buffer.type_text(text);
                        self.reveal_caret();
                    }
                    Ime::Disabled => self.preedit = None,
                    Ime::Enabled => {}
                }
                true
            }
            Event::KeyDown(key) => {
                if self.preedit.is_some() {
                    return false; // the input method owns the keyboard
                }
                // In the gutter (S21): Space clicks the icon; typing
                // goes back to the text.
                if let Some(at) = self.gutter_focus.take() {
                    cx.set_needs_display();
                    cx.accessibility_changed();
                    if matches!(
                        key.logical_key,
                        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Space)
                    ) {
                        self.marker_clicks.push(at);
                        return true;
                    }
                }
                self.blink_epoch = Instant::now();
                self.key(cx, key)
            }
            // A diff's pane (D-300): up and down go to its one scroll.
            Event::Scroll { dx, dy, .. } if self.scroll_sink.is_some() => {
                if let Some(sink) = &self.scroll_sink {
                    sink.set(sink.get() + *dy);
                }
                if *dx != 0.0 {
                    self.scroll_by(*dx, 0.0);
                }
                cx.set_needs_display();
                true
            }
            // ⌘-wheel zooms the font (D-589): a point a notch, or a point
            // per 30 px of a trackpad's scroll.
            Event::Scroll { dy, precise, .. }
                if cx.modifiers().super_key()
                    && self.visuals.zoom_gestures
                    && self.font_zoom.is_some() =>
            {
                let step = if *precise { -dy / 30.0 } else { -dy.signum() };
                if let Some(z) = &self.font_zoom {
                    z.set(z.get() + step);
                }
                cx.set_needs_display();
                true
            }
            Event::Magnify { delta, .. }
                if self.visuals.zoom_gestures && self.font_zoom.is_some() =>
            {
                if let Some(z) = &self.font_zoom {
                    z.set(z.get() + *delta * 20.0);
                }
                cx.set_needs_display();
                true
            }
            Event::Scroll { dx, dy, precise } => {
                // Gone while the text moves under it (S23).
                self.set_lens(cx, None);
                if *precise {
                    self.scroll_by(*dx, *dy);
                } else {
                    self.scroll_by(*dx, 0.0);
                    self.momentum.wheel(*dy);
                    cx.request_animation();
                }
                true
            }
            // A fold marker or a placeholder (D-212); a doc comment's icon
            // or a rendered one (D-215).
            Event::MouseDown { pos, .. } if self.fold_click(*pos) => true,
            Event::MouseDown { pos, .. } if self.doc_click(*pos) => true,
            // A hint's piece over a line (D-481): the owner's; elsewhere on
            // a hint row, nothing (no caret goes there).
            // A table's marker (D-1092): the owner's menu.
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Left,
                click_count,
            } if self.table_marker_click(*pos, *click_count >= 2) => true,
            Event::MouseDown { pos, .. } if self.hint_part_at(*pos).is_some() => {
                if let Some(h) = self.hint_part_at(*pos) {
                    self.hint_clicks.push(h);
                }
                true
            }
            Event::MouseDown { pos, .. } if self.on_hint_row(*pos) => true,
            // The minimap: grab the slider where pressed, or centre it on
            // the press, then follow the mouse (D-147).
            Event::MouseDown { pos, .. }
                if self.minimap && contains(&self.minimap_rect(), *pos) =>
            {
                let (top, h) = self.mini_slider();
                let grab = if pos.1 >= top && pos.1 < top + h {
                    pos.1 - top
                } else {
                    h / 2.0
                };
                self.mini_grab = Some(grab);
                self.drag_mini(pos.1);
                cx.set_needs_display_in(self.minimap_rect());
                true
            }
            Event::MouseDragged { pos } if self.mini_grab.is_some() => {
                self.drag_mini(pos.1);
                true
            }
            // The horizontal scrollbar: grab its thumb, or page (D-187).
            Event::MouseDown { pos, .. } if self.bars.hit(&self.h_geometry(), *pos) => {
                if let Some((x, _)) = self.bars.press(&self.h_geometry(), *pos) {
                    self.scroll_x = self.snap(x);
                }
                cx.set_needs_display_in(self.h_bar_row().unwrap_or_default());
                true
            }
            Event::MouseDragged { pos } if self.bars.dragging() => {
                if let Some((x, _)) = self.bars.drag(&self.h_geometry(), *pos) {
                    self.scroll_x = self.snap(x);
                }
                true
            }
            // The problems widget (D-590): the counts go to the next
            // problem, the level steps on, the arrows go back and on.
            // A debug value clicked (S22): its popup, the owner's.
            Event::MouseDown {
                pos, click_count, ..
            } if *click_count == 1 && self.value_part_at(*pos).is_some() => {
                if let Some(c) = self.value_part_at(*pos) {
                    self.value_clicks.push(c);
                }
                true
            }
            // The floating button (S22): its action.
            Event::MouseDown { pos, .. }
                if self.floating_rect().is_some_and(|r| contains(&r, *pos)) =>
            {
                if let Some(b) = &self.floating {
                    cx.dispatch_action(b.action.clone());
                }
                self.floating_pressed = true;
                self.damage_floating(cx);
                true
            }
            Event::MouseDown { pos, .. } if self.widget_part(*pos).is_some() => {
                match self.widget_part(*pos) {
                    // The level: its menu, the owner's (S19).
                    Some(1) => {
                        self.level_menu = Some(*pos);
                    }
                    Some(2) => {
                        self.go_to_problem(false);
                    }
                    _ => {
                        self.go_to_problem(true);
                    }
                }
                cx.set_needs_display();
                true
            }
            // A stripe mark: to its problem, its message shown (D-590).
            Event::MouseDown { pos, .. } if self.stripe_problem_at(*pos).is_some() => {
                if let Some(i) = self.stripe_problem_at(*pos) {
                    self.go_to_problem_at(i);
                }
                cx.set_needs_display();
                true
            }
            // The scrollbar: grab the thumb where pressed, or centre it on
            // the press elsewhere in the track, then follow the mouse.
            Event::MouseDown { pos, .. }
                if contains(&self.track_rect(), *pos) && self.shows_thumb() =>
            {
                let (top, h) = self.thumb(self.track_rect());
                let grab = if pos.1 >= top && pos.1 < top + h {
                    pos.1 - top
                } else {
                    h / 2.0
                };
                self.thumb_grab = Some(grab);
                self.drag_thumb(pos.1);
                true
            }
            // The execution line's number pressed (S22): dragged, it
            // sets the execution point where it's let go.
            Event::MouseDown { pos, button, .. }
                if *button == winit::event::MouseButton::Left
                    && self.in_numbers(*pos)
                    && self.sticky_at(*pos).is_none()
                    && self.execution_line.is_some_and(|l| {
                        l == self.line_of_row(
                            ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h) as usize,
                        )
                    })
                    && !cx.modifiers().shift_key()
                    && !cx.modifiers().alt_key() =>
            {
                let l = self.execution_line.unwrap_or(0);
                self.exec_drag = Some((l, l));
                true
            }
            Event::MouseDragged { pos } if self.exec_drag.is_some() => {
                let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
                let to = self
                    .line_of_row(row)
                    .min(self.buffer.line_count().saturating_sub(1));
                if let Some((from, at)) = self.exec_drag
                    && at != to
                {
                    cx.set_needs_display_in(self.row_rect(at));
                    cx.set_needs_display_in(self.row_rect(to));
                    self.exec_drag = Some((from, to));
                }
                true
            }
            Event::MouseUp { .. } if self.exec_drag.is_some() => {
                if let Some((from, to)) = self.exec_drag.take() {
                    cx.set_needs_display_in(self.row_rect(to));
                    if to != from {
                        self.exec_moves.push(to);
                    } else {
                        // Not dragged: a click on its number, as any.
                        self.gutter_clicks.push(GutterClick {
                            line: from,
                            right: false,
                            middle: false,
                            shift: false,
                            alt: false,
                        });
                        cx.set_needs_display_in(self.row_rect(from));
                    }
                }
                true
            }
            // A breakpoint's dot pressed (S22): dragged, it moves (⌥: a
            // copy) where it's let go; else a click on its number.
            Event::MouseDown { pos, button, .. }
                if *button == winit::event::MouseButton::Left
                    && self.in_numbers(*pos)
                    && self.sticky_at(*pos).is_none()
                    && !cx.modifiers().shift_key()
                    && {
                        let l = self.line_of_row(
                            ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h) as usize,
                        );
                        self.breakpoints.iter().any(|m| m.line == l)
                    } =>
            {
                let l = self
                    .line_of_row(((pos.1 - self.bounds.y + self.scroll_y) / self.line_h) as usize);
                self.bp_drag = Some((l, l, cx.modifiers().alt_key()));
                true
            }
            Event::MouseDragged { pos } if self.bp_drag.is_some() => {
                let row = ((pos.1 - self.bounds.y + self.scroll_y) / self.line_h).max(0.0) as usize;
                let to = self
                    .line_of_row(row)
                    .min(self.buffer.line_count().saturating_sub(1));
                if let Some((from, at, copy)) = self.bp_drag
                    && at != to
                {
                    cx.set_needs_display_in(self.row_rect(at));
                    cx.set_needs_display_in(self.row_rect(to));
                    self.bp_drag = Some((from, to, copy));
                }
                true
            }
            Event::MouseUp { .. } if self.bp_drag.is_some() => {
                if let Some((from, to, copy)) = self.bp_drag.take() {
                    cx.set_needs_display_in(self.row_rect(to));
                    if to != from {
                        self.bp_moves.push((from, to, copy));
                    } else {
                        // Not dragged: a click on its number, as any.
                        self.gutter_clicks.push(GutterClick {
                            line: from,
                            right: false,
                            middle: false,
                            shift: false,
                            alt: copy,
                        });
                        cx.set_needs_display_in(self.row_rect(from));
                    }
                }
                true
            }
            // A click on a line number: a breakpoint (D-167).
            Event::MouseDown { pos, button, .. }
                if self.in_numbers(*pos) && self.sticky_at(*pos).is_none() =>
            {
                let line = self
                    .line_of_row(((pos.1 - self.bounds.y + self.scroll_y) / self.line_h) as usize);
                if line < self.buffer.line_count() {
                    let m = cx.modifiers();
                    self.gutter_clicks.push(GutterClick {
                        line,
                        right: *button == winit::event::MouseButton::Right,
                        middle: *button == winit::event::MouseButton::Middle,
                        shift: m.shift_key(),
                        alt: m.alt_key(),
                    });
                    cx.set_needs_display_in(self.row_rect(line));
                }
                true
            }
            // A right-click on a blame annotation: the owner's menu
            // (D-662); ⌃-click on macOS too.
            Event::MouseDown { pos, button, .. }
                if (*button == winit::event::MouseButton::Right
                    || (cfg!(target_os = "macos") && cx.modifiers().control_key()))
                    && self.sticky_at(*pos).is_none()
                    && self.annotation_line_at(*pos).is_some() =>
            {
                if let Some(line) = self.annotation_line_at(*pos) {
                    self.annotation_menus.push((line, *pos));
                }
                true
            }
            // A blame annotation: the owner shows its commit (D-156).
            Event::MouseDown { pos, .. }
                if self.annotations.is_some()
                    && pos.0 < self.bounds.x + self.annotation_w
                    && self.sticky_at(*pos).is_none() =>
            {
                let line = self
                    .line_of_row(((pos.1 - self.bounds.y + self.scroll_y) / self.line_h) as usize);
                if self
                    .annotations
                    .as_ref()
                    .is_some_and(|a| a.get(line).is_some_and(Option::is_some))
                {
                    self.annotation_clicks.push(line);
                    cx.set_needs_display_in(self.row_rect(line));
                }
                true
            }
            // A change marker: the owner shows the change (D-152).
            Event::MouseDown { pos, .. }
                if self.sticky_at(*pos).is_none() && self.change_at(*pos).is_some() =>
            {
                if let Some(i) = self.change_at(*pos) {
                    self.change_clicks.push(i);
                    let r = self.change_column(&self.changes[i]);
                    cx.set_needs_display_in(r);
                }
                true
            }
            Event::MouseDown { pos, .. }
                if self.sticky_at(*pos).is_none() && self.marker_at(*pos).is_some() =>
            {
                // A gutter icon: the owner acts on it (runs it, D-142).
                if let Some((l, i)) = self.marker_at(*pos) {
                    self.marker_clicks.push((l, i));
                    // A frame, so the owner sees the click.
                    cx.set_needs_display_in(self.marker_rect_at(l, i));
                }
                true
            }
            // A right-click on a sticky line: their menu (S19).
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Right,
                ..
            } if self.sticky_at(*pos).is_some() => {
                self.sticky_menu = Some(*pos);
                true
            }
            Event::MouseDown {
                pos, click_count, ..
            } if self.sticky_at(*pos).is_some() => {
                // A sticky header: go to its line, which scrolls to sit
                // where the header was (D-141).
                let line = self.sticky_at(*pos).unwrap_or(0);
                let slot = self
                    .sticky_drawn
                    .iter()
                    .position(|&(l, _)| l == line)
                    .unwrap_or(0);
                let _ = click_count;
                self.blink_epoch = Instant::now();
                let indent = self
                    .buffer
                    .line(line)
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count();
                self.buffer
                    .set_caret(self.buffer.line_col_to_char(line, indent), false);
                let to = (self.row_of(line).saturating_sub(slot)) as f32 * self.line_h;
                self.scroll_y = self.snap(to.clamp(0.0, self.max_scroll_y()));
                true
            }
            // A right-click in the text: the caret there (unless it's in
            // the selection, which the menu then acts on), and the
            // owner's context menu (D-244).
            Event::MouseDown {
                pos,
                button: winit::event::MouseButton::Right,
                ..
            } if contains(&self.text_rect(), *pos) => {
                let at = self.hit(pos.0, pos.1, cx.scale());
                let sel = self.buffer.selected_range();
                if !(sel.start < sel.end && sel.contains(&at)) {
                    self.buffer.set_caret(at, false);
                }
                self.dragging = false;
                self.context_menu = Some(*pos);
                self.invalidate_changes(cx, &before, edited_line);
                true
            }
            Event::MouseDown {
                pos, click_count, ..
            } => {
                self.blink_epoch = Instant::now();
                let at = self.hit(pos.0, pos.1, cx.scale());
                // ⌘-click: go to the declaration of what's under it (not
                // with ⌥⇧ too: that adds a block, S23).
                let adding = cx.modifiers().alt_key() && cx.modifiers().shift_key();
                if cx.modifiers().super_key() && *click_count == 1 && !adding {
                    self.buffer.set_caret(at, false);
                    self.link = None;
                    self.link_candidate = None;
                    cx.dispatch_action(oxide_ui::kit::actions::GOTO_DECLARATION);
                    self.invalidate_changes(cx, &before, edited_line);
                    return true;
                }
                let m = cx.modifiers();
                self.column_anchor = None;
                // Pressed in the selection (S22): it may be dragged.
                let sel = self.buffer.selected_range();
                if *click_count == 1
                    && TEXT_DRAG.with(std::cell::Cell::get)
                    && !m.shift_key()
                    && !self.column_mode
                    && self.buffer.selections().len() == 1
                    && sel.start < sel.end
                    && sel.start <= at
                    && at < sel.end
                    && !self.buffer.read_only()
                {
                    self.text_drag = Some(TextDrag {
                        range: sel,
                        at,
                        press: *pos,
                        active: false,
                        drop: None,
                    });
                    self.dragging = false;
                    return true;
                }
                self.add_drag = None;
                match click_count {
                    // ⌥⇧⌘-drag (S23): another rectangular block, the
                    // selections there kept.
                    1 if m.alt_key() && m.shift_key() && m.super_key() => {
                        let keep = self.buffer.selections();
                        let cell = self.cell_at(*pos);
                        self.buffer.column_select_keeping(&keep, cell, cell);
                        self.add_drag = Some(AddDrag::Block(keep, cell));
                        self.dragging = true;
                        self.drag_moved = false;
                        self.invalidate_changes(cx, &before, edited_line);
                        return true;
                    }
                    // ⌥⇧-click: add a caret, or remove the one there (D-211);
                    // dragged on, it selects from there (S23).
                    1 if m.alt_key() && m.shift_key() => {
                        let n = self.buffer.selections().len();
                        self.buffer.toggle_caret(at);
                        let added = self.buffer.selections().len() > n;
                        self.add_drag = added.then_some(AddDrag::Range);
                        self.dragging = added;
                        self.drag_moved = false;
                        self.invalidate_changes(cx, &before, edited_line);
                        return true;
                    }
                    // ⌥⇧-double-click (S23): the word added as a selection.
                    2 if m.alt_key() && m.shift_key() => {
                        self.buffer.add_word_selection(at);
                        self.dragging = false;
                        self.drag_moved = false;
                        self.invalidate_changes(cx, &before, edited_line);
                        return true;
                    }
                    // ⌥-drag (a plain drag in Column Selection Mode): a
                    // column selection.
                    1 if m.alt_key() != self.column_mode && !m.shift_key() => {
                        if m.alt_key() {
                            self.alt_press = Some(at);
                        }
                        let cell = self.cell_at(*pos);
                        self.column_anchor = Some(cell);
                        self.buffer.column_select(cell, cell);
                    }
                    2 => match camel_humps() {
                        (true, true) => self.buffer.select_hump(at),
                        _ => self.buffer.select_word(at),
                    },
                    3 => {
                        let (line, _) = self.buffer.char_to_line_col(at);
                        self.buffer.select_line(line);
                    }
                    _ => {
                        self.buffer.set_caret(at, m.shift_key());
                        // Past the line's end, with virtual space (S23).
                        self.buffer.virtual_space = VIRTUAL_SPACE.with(std::cell::Cell::get);
                        if !m.shift_key() {
                            self.buffer.place_virtual(self.cell_at(*pos).1);
                        }
                    }
                }
                self.dragging = *click_count == 1;
                self.drag_moved = false;
                true
            }
            Event::MouseDragged { pos } if self.thumb_grab.is_some() => {
                self.drag_thumb(pos.1);
                true
            }
            // The selection dragged (S22): where it would go shown.
            Event::MouseDragged { pos } if self.text_drag.is_some() => {
                let old = self.drop_caret_rect();
                let inside = contains(&self.text_rect(), *pos);
                let at = inside.then(|| self.hit(pos.0, pos.1, cx.scale()));
                if let Some(d) = self.text_drag.as_mut() {
                    let far = (pos.0 - d.press.0).abs() + (pos.1 - d.press.1).abs() > 4.0;
                    d.active |= far;
                    d.drop = if d.active { at } else { None };
                }
                for r in old.into_iter().chain(self.drop_caret_rect()) {
                    cx.set_needs_display_in(r);
                }
                true
            }
            Event::MouseUp { pos, .. } if self.text_drag.is_some() => {
                let Some(d) = self.text_drag.take() else {
                    return true;
                };
                if let Some(r) = d.drop.map(|_| ()).and(self.drop_caret_rect_of(&d)) {
                    cx.set_needs_display_in(r);
                }
                if !d.active {
                    // A click in the selection: the caret there.
                    self.buffer.set_caret(d.at, false);
                    self.clicks.push(d.at);
                } else if let Some(to) = d.drop {
                    if to < d.range.start || to > d.range.end {
                        let text = self.buffer.rope().slice(d.range.clone()).to_string();
                        let n = d.range.end - d.range.start;
                        let copy = cx.modifiers().alt_key();
                        let mut edits = vec![(to..to, text)];
                        if !copy {
                            edits.push((d.range.clone(), String::new()));
                        }
                        // Where the text lands, after the edits.
                        let start = if !copy && to > d.range.end {
                            to - n
                        } else {
                            to
                        };
                        self.buffer.apply_edits(edits, start + n);
                        self.buffer.set_selections(&[Selection {
                            anchor: start,
                            head: start + n,
                        }]);
                    }
                } else if !contains(&self.text_rect(), *pos) {
                    let text = self.buffer.rope().slice(d.range.clone()).to_string();
                    self.text_drops.push(TextDrop {
                        text,
                        at: *pos,
                        copy: cx.modifiers().alt_key(),
                        range: d.range.clone(),
                        version: self.buffer.version(),
                    });
                }
                cx.set_needs_display();
                true
            }
            Event::MouseDragged { pos } => {
                if self.dragging {
                    self.drag_moved = true;
                    // Adding a selection (S23).
                    if let Some(add) = &self.add_drag {
                        match add {
                            AddDrag::Range => {
                                let at = self.hit(pos.0, pos.1, cx.scale());
                                self.buffer.extend_primary(at);
                            }
                            AddDrag::Block(keep, anchor) => {
                                let (keep, anchor) = (keep.clone(), *anchor);
                                let head = self.cell_at(*pos);
                                self.buffer.column_select_keeping(&keep, anchor, head);
                            }
                        }
                        self.reveal_caret();
                        return true;
                    }
                    if let Some(anchor) = self.column_anchor {
                        let head = self.cell_at(*pos);
                        self.buffer.column_select(anchor, head);
                    } else {
                        let at = self.hit(pos.0, pos.1, cx.scale());
                        self.buffer.set_caret(at, true);
                    }
                    self.reveal_caret();
                }
                true
            }
            Event::MouseUp { .. } => {
                // A plain click (pressed and let go without dragging):
                // owners may act on it (a console's links, D-181).
                if self.dragging && !self.drag_moved && self.buffer.sel.is_empty() {
                    self.clicks.push(self.buffer.caret());
                }
                if let Some(at) = self.alt_press.take()
                    && !self.drag_moved
                {
                    self.alt_clicks.push(at);
                }
                self.dragging = false;
                self.column_anchor = None;
                self.add_drag = None;
                self.thumb_grab = None;
                if std::mem::take(&mut self.floating_pressed) {
                    self.damage_floating(cx);
                }
                if self.bars.release()
                    && let Some(bar) = self.h_bar_row()
                {
                    cx.set_needs_display_in(bar);
                }
                if self.mini_grab.take().is_some() {
                    cx.set_needs_display_in(self.minimap_rect());
                }
                true
            }
            Event::MouseMoved { pos } => {
                self.mouse = Some(*pos);
                self.set_hint_hover(cx, Some(*pos));
                self.set_table_hover(cx, Some(*pos));
                // Over the floating button: its tip (S22).
                let on = self.floating_rect().is_some_and(|r| contains(&r, *pos));
                if on != self.floating_hover {
                    for r in self
                        .floating_rect()
                        .into_iter()
                        .chain(self.floating_tip_rect())
                    {
                        cx.set_needs_display_in(r);
                    }
                    self.floating_hover = on;
                    if let Some(r) = self.floating_tip_rect() {
                        cx.set_needs_display_in(r);
                    }
                }
                // Over a stripe mark: its message beside it (D-590).
                let over_mark = self.stripe_problem_at(*pos);
                if over_mark != self.stripe_hover {
                    if let Some(t) = self.stripe_tip.take() {
                        cx.set_needs_display_in(t);
                    }
                    self.stripe_hover = over_mark;
                    self.stripe_tip = over_mark.and_then(|i| self.stripe_tip_rect(i));
                    if let Some(t) = self.stripe_tip {
                        cx.set_needs_display_in(t);
                    }
                }
                // Over the scrollbar, not a mark: the lens (S23).
                let lens = (self.visuals.scrollbar_lens
                    && over_mark.is_none()
                    && contains(&self.track_rect(), *pos))
                .then(|| self.lens_at(pos.1))
                .flatten();
                self.set_lens(cx, lens);
                let in_gutter = contains(&self.content_rect(), *pos)
                    && pos.0 < self.bounds.x + self.gutter_width();
                self.set_gutter_hover(cx, in_gutter);
                let over_annotation = self.annotation_line_at(*pos);
                self.set_annotation_hover(cx, over_annotation);
                self.set_inline_blame_hover(cx, Some(*pos));
                // Over a number: its breakpoint dot fades in (D-242).
                let over = self.number_line(*pos);
                self.set_number_hover(cx, over);
                // Near the bottom of the text: the horizontal bar shows
                // (it hides 2 s after the mouse leaves, D-192).
                let t = self.text_rect();
                if self.max_scroll_x() > 0.0
                    && contains(&t, *pos)
                    && pos.1 >= t.y + t.h - 2.0 * scrollbars::BAR
                {
                    let shown = self.h_bar_row().is_some();
                    self.bars.wake_h();
                    if !shown && let Some(row) = self.h_bar_row() {
                        cx.set_needs_display_in(row);
                    }
                }
                if self.minimap {
                    let (top, h) = self.mini_slider();
                    let over =
                        contains(&self.minimap_rect(), *pos) && pos.1 >= top && pos.1 < top + h;
                    if over != self.mini_hover {
                        self.mini_hover = over;
                        cx.set_needs_display_in(self.minimap_rect());
                    }
                }
                // Hover docs: a new word starts the rest timer. Not on a
                // hint row (D-484): it isn't the line under it.
                let word = (pos.0 >= self.text_x()
                    && contains(&self.text_rect(), *pos)
                    && !self.on_hint_row(*pos))
                .then(|| self.hit(pos.0, pos.1, cx.scale()))
                .and_then(|at| self.word_at(at));
                if word.as_ref() != self.hover_word.as_ref().map(|(w, _)| w) {
                    let now = Instant::now();
                    self.hover_asked = None;
                    if let Some(w) = &word {
                        // Wake (repainting one cell) when the rest is long
                        // enough to ask.
                        let delay = self.hover_delay.unwrap_or(HOVER_DELAY);
                        cx.set_needs_display_in_at(self.char_rect(w.start), now + delay);
                    }
                    self.hover_word = word.map(|w| (w, now));
                }
                // ⌘ over a word: a candidate; it's underlined once it
                // resolves (not words in comments, strings, prose).
                self.link_candidate = if cx.modifiers().super_key() && !self.on_hint_row(*pos) {
                    self.link_at(*pos, cx.scale())
                } else {
                    None
                };
                let still = |l: &(usize, Range<usize>)| {
                    self.link_candidate
                        .as_ref()
                        .is_some_and(|(line, bytes, _)| (*line, bytes.clone()) == *l)
                };
                if !self.link.as_ref().is_some_and(still) {
                    self.link = None;
                }
                let hover = self
                    .diag_hitboxes
                    .iter()
                    .find(|(r, _)| {
                        pos.0 >= r.x && pos.0 <= r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
                    })
                    .map(|(_, i)| *i);
                self.hover = hover;
                true
            }
            Event::MouseExited => {
                self.mouse = None;
                self.set_lens(cx, None);
                self.set_hint_hover(cx, None);
                self.set_table_hover(cx, None);
                self.set_gutter_hover(cx, false);
                self.set_annotation_hover(cx, None);
                self.set_inline_blame_hover(cx, None);
                self.set_number_hover(cx, None);
                self.hover = None;
                self.link = None;
                self.link_candidate = None;
                true
            }
            Event::FocusGained | Event::FocusLost => {
                if self.gutter_focus.take().is_some() {
                    cx.set_needs_display();
                }
                self.blink_epoch = Instant::now();
                // Caret and selection color depend on focus.
                cx.set_needs_display_in(self.row_rect(before.caret_line));
                if let Some((a, b)) = before.sel_lines {
                    for l in a..=b {
                        cx.set_needs_display_in(self.row_rect(l));
                    }
                }
                true
            }
            _ => false,
        };
        self.check_snippet();
        self.sync_wrap();
        self.open_folds_at_carets();
        if self.fold_generation != folds {
            self.line_spans.clear();
            cx.set_needs_display();
        }
        self.invalidate_changes(cx, &before, edited_line);
        if self.buffer.version() != before.version {
            cx.accessibility_changed();
        }
        handled
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if self.preedit.is_some() {
            return false; // the input method owns the keyboard
        }
        // Focus Gutter (S21): the keys move among its icons.
        self.bounds = cx.bounds();
        if let Some(handled) = self.gutter_command(action) {
            cx.set_needs_display();
            cx.accessibility_changed();
            return handled;
        }
        // A composer: Enter sends, ⇧Enter starts a line (D-260).
        if self.submit_on_enter
            && *action == oxide_ui::kit::actions::INSERT_NEWLINE
            && !cx.modifiers().shift_key()
        {
            self.submitted = true;
            return true;
        }
        if self.read_only && !Self::allowed_read_only(action) {
            return false;
        }
        self.bounds = cx.bounds();
        // Text changed through another view since our last frame (or by
        // an edit made for us): repaint it all before this event's own
        // damage is worked out.
        self.buffer.catch_up();
        if self.buffer.take_dirty().is_some() {
            self.line_spans.clear();
            cx.set_needs_display();
        }
        self.sync_wrap();
        let before = self.state();
        let edited_line = before.caret_line;
        // The caret shows solid again after a command it carries out, not
        // after one it only passes on (a tool window's toggle reaching the
        // focused editor first; D-1141).
        let epoch = self.blink_epoch;
        self.blink_epoch = Instant::now();
        let folds = self.fold_generation;
        let handled = self.command(action);
        if !handled {
            self.blink_epoch = epoch;
        }
        // Its tooltip may fall on rows a scroll blitted: draw it all.
        use oxide_ui::kit::actions::{NEXT_ERROR, PREVIOUS_ERROR};
        if handled && (*action == NEXT_ERROR || *action == PREVIOUS_ERROR) {
            cx.set_needs_display();
        }
        self.sync_wrap();
        self.check_snippet();
        if std::mem::take(&mut self.wants_completion) {
            cx.dispatch_action(oxide_ui::kit::actions::CODE_COMPLETION);
        }
        self.open_folds_at_carets();
        // Folding moved every row below: repaint the view.
        if self.fold_generation != folds {
            self.line_spans.clear();
            cx.set_needs_display();
        }
        if handled {
            self.invalidate_changes(cx, &before, edited_line);
            if self.buffer.version() != before.version {
                cx.accessibility_changed();
            }
        }
        handled
    }

    fn validate(&self, action: &Action) -> bool {
        use oxide_ui::kit::actions::*;
        if self.read_only && !Self::allowed_read_only(action) {
            return false;
        }
        if *action == CANCEL {
            return !self.buffer.sel.is_empty()
                || self.snippet.is_some()
                || self.buffer.has_extra_carets();
        }
        if *action == UNSELECT_OCCURRENCE {
            return self.buffer.has_extra_carets();
        }
        if *action == COLLAPSE_SELECTION {
            return !self.buffer.sel.is_empty();
        }
        // A plain text box keeps ⇧⏎ a newline at the caret (D-587).
        if *action == START_NEW_LINE {
            return self.gutter;
        }
        if *action == NEXT_CHANGE || *action == PREVIOUS_CHANGE {
            return !self.changes.is_empty();
        }
        // Without problems, F2 goes on to whoever else has it (D-584).
        if *action == NEXT_ERROR || *action == PREVIOUS_ERROR {
            return !self.diagnostics.is_empty();
        }
        if *action == EXPAND_REGION {
            let line = self.buffer.char_to_line_col(self.buffer.caret()).0;
            return self.collapsed().iter().any(|f| f.1 == line);
        }
        if *action == COLLAPSE_REGION || *action == COLLAPSE_ALL_REGIONS {
            return self.scopes.is_some();
        }
        if *action == EXPAND_ALL_REGIONS {
            return !self.folds.is_empty();
        }
        // S19's folding: with a syntax tree.
        if [
            EXPAND_RECURSIVELY,
            COLLAPSE_RECURSIVELY,
            EXPAND_DOC_COMMENTS,
            COLLAPSE_DOC_COMMENTS,
        ]
        .contains(action)
            || EXPAND_TO_LEVEL.contains(action)
            || EXPAND_ALL_TO_LEVEL.contains(action)
        {
            return self.scopes.is_some();
        }
        // Find Next skips an occurrence while there are several carets.
        if *action == FIND_NEXT {
            return self.buffer.has_extra_carets();
        }
        if [
            TRANSPOSE,
            SORT_LINES,
            REVERSE_LINES,
            AUTO_INDENT_LINES,
            FIND_WORD_AT_CARET,
            SCROLL_TO_CENTER,
            CARET_TO_PAGE_TOP,
            CARET_TO_PAGE_BOTTOM,
            CARET_TO_PAGE_TOP_SEL,
            CARET_TO_PAGE_BOTTOM_SEL,
            NEXT_PARAGRAPH,
            PREVIOUS_PARAGRAPH,
            NEXT_PARAGRAPH_SEL,
            PREVIOUS_PARAGRAPH_SEL,
        ]
        .contains(action)
        {
            return true;
        }
        if *action == COLUMN_MODE || *action == TOGGLE_SOFT_WRAP {
            return true;
        }
        if *action == TOGGLE_RENDERED_DOC || *action == TOGGLE_ALL_RENDERED_DOCS {
            return self.scopes.is_some();
        }
        if *action == INSERT_BACKTAB {
            return self.snippet.is_some() || self.buffer.has_key_hook();
        }
        if *action == UNDO {
            return self.buffer.can_undo();
        }
        [
            MOVE_UP,
            MOVE_DOWN,
            MOVE_LEFT,
            MOVE_RIGHT,
            MOVE_WORD_LEFT,
            MOVE_WORD_RIGHT,
            MOVE_TO_BEGINNING_OF_LINE,
            MOVE_TO_END_OF_LINE,
            MOVE_TO_BEGINNING_OF_DOCUMENT,
            MOVE_TO_END_OF_DOCUMENT,
            PAGE_UP,
            PAGE_DOWN,
            MOVE_UP_SEL,
            MOVE_DOWN_SEL,
            MOVE_LEFT_SEL,
            MOVE_RIGHT_SEL,
            MOVE_WORD_LEFT_SEL,
            MOVE_WORD_RIGHT_SEL,
            MOVE_TO_BEGINNING_OF_LINE_SEL,
            MOVE_TO_END_OF_LINE_SEL,
            MOVE_TO_BEGINNING_OF_DOCUMENT_SEL,
            MOVE_TO_END_OF_DOCUMENT_SEL,
            PAGE_UP_SEL,
            PAGE_DOWN_SEL,
            DELETE_BACKWARD,
            DELETE_FORWARD,
            DELETE_WORD_BACKWARD,
            DELETE_WORD_FORWARD,
            MOVE_WORD_LEFT_HUMPS,
            MOVE_WORD_RIGHT_HUMPS,
            MOVE_WORD_LEFT_HUMPS_SEL,
            MOVE_WORD_RIGHT_HUMPS_SEL,
            DELETE_WORD_BACKWARD_HUMPS,
            DELETE_WORD_FORWARD_HUMPS,
            DELETE_LINE,
            INSERT_NEWLINE,
            INSERT_TAB,
            SELECT_ALL,
            COPY,
            CUT,
            PASTE,
            REDO,
            DUPLICATE_LINE,
            MOVE_LINE_UP,
            MOVE_LINE_DOWN,
            JOIN_LINES,
            TOGGLE_CASE,
            SAVE_ALL,
            ADD_NEXT_OCCURRENCE,
            SELECT_ALL_OCCURRENCES,
            CARETS_TO_LINE_ENDS,
            CLONE_CARET_ABOVE,
            CLONE_CARET_BELOW,
            START_NEW_LINE_BEFORE,
            COMPLETE_STATEMENT,
            MATCH_BRACE,
            CODE_BLOCK_START,
            CODE_BLOCK_END,
            MOVE_ELEMENT_LEFT,
            MOVE_ELEMENT_RIGHT,
            PASTE_PLAIN,
        ]
        .contains(action)
    }

    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        let d = self
            .wheel_rest
            .take(self.momentum.step_at(dt, oxide_ui::anim::WHEEL_RATE));
        if d != 0.0 {
            let before = (self.scroll_x, self.scroll_y);
            self.scroll_by(0.0, d);
            self.wheel_rest.keep(d, self.scroll_y - before.1);
            self.scroll_damage(cx, before);
        }
        let fading = self.step_gutter_fades(cx, dt);
        let sliding = self.step_annotations(cx, dt);
        self.momentum.velocity != 0.0 || fading || sliding
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        Some(self.caret_rect)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::MultilineTextInput);
        cx.node.set_label(
            self.path
                .as_ref()
                .map_or("Editor".to_string(), |p| p.display().to_string()),
        );
        // In the gutter (S21): the icon's tooltip is what's read.
        if let Some(text) = self.gutter_focus_text() {
            cx.node.set_description(text);
        }
    }

    oxide_ui::impl_as_any!();
}

/// A problem's underline (D-710) in its colour and shape.
fn underline(cx: &mut DrawCx, effect: Effect, color: Color, x0: f32, x1: f32, y: f32) {
    match effect {
        Effect::Wave => wavy(cx, x0, x1, y, color),
        Effect::Underline | Effect::BoldUnderline => {
            let h = if effect == Effect::BoldUnderline {
                2.0
            } else {
                1.0
            };
            cx.scene
                .quad(Quad::fill(Rect::new(x0, y + 1.0, x1 - x0, h), color));
        }
        Effect::Dotted | Effect::BoldDotted => {
            let (w, gap): (f32, f32) = if effect == Effect::BoldDotted {
                (2.0, 4.0)
            } else {
                (1.0, 2.0)
            };
            let mut x = x0;
            while x < x1 {
                cx.scene
                    .quad(Quad::fill(Rect::new(x, y + 1.0, w.min(x1 - x), w), color));
                x += gap;
            }
        }
        Effect::None => {}
    }
}

/// JetBrains-style waved underline from `x0` to `x1` at baseline `y`.
fn wavy(cx: &mut DrawCx, x0: f32, x1: f32, y: f32, color: Color) {
    let step = 1.0;
    let mut x = x0;
    while x < x1 {
        // Triangle wave, period 4 px, amplitude 1.5 px.
        let phase = ((x - x0) % 4.0) / 4.0;
        let dy = if phase < 0.5 {
            phase * 2.0
        } else {
            2.0 - phase * 2.0
        } * 2.0
            - 1.0;
        cx.scene.quad(Quad::fill(
            Rect::new(x, y + dy * 1.5, step + 0.5, 1.2),
            color,
        ));
        x += step;
    }
}

/// IntelliJ's bold dotted underline (`BOLD_DOTTED_LINE`, D-629) from `x0`
/// to `x1` at baseline `y`: a runtime error's.
fn dotted(cx: &mut DrawCx, x0: f32, x1: f32, y: f32) {
    let mut x = x0;
    while x < x1 {
        cx.scene.quad(
            Quad::fill(
                Rect::new(x, y, 2.0_f32.min(x1 - x), 2.0),
                theme::EDITOR_RUNTIME_ERROR.get(),
            )
            .rounded(1.0),
        );
        x += 4.0;
    }
}

/// Which of a selection row's corners round (D-245): top left, top right,
/// bottom left, bottom right; those its row above or below doesn't cover
/// (from and to x), where the outline turns outwards.
fn selection_corners(
    (x0, x1): (f32, f32),
    above: Option<(f32, f32)>,
    below: Option<(f32, f32)>,
) -> [bool; 4] {
    let start = |n: Option<(f32, f32)>| n.is_some_and(|(a, b)| a <= x0 + 0.5 && x0 < b - 0.5);
    let end = |n: Option<(f32, f32)>| n.is_some_and(|(a, b)| a < x1 - 0.5 && x1 <= b + 0.5);
    [!start(above), !end(above), !start(below), !end(below)]
}

/// The fillets in a selection row's inward corners (D-246): where the row
/// above or below runs on past this row's start or end, the square just
/// outside the corner (in this row, against the neighbour), the centre of
/// the arc that rounds it, and its radius (no wider than the neighbour runs
/// on, nor half the row).
fn selection_fillets(
    r: Rect,
    above: Option<(f32, f32)>,
    below: Option<(f32, f32)>,
) -> Vec<(Rect, (f32, f32), f32)> {
    let (x0, x1) = (r.x, r.x + r.w);
    let max = SELECTION_RADIUS.min(r.h / 2.0);
    let mut out = Vec::new();
    for (n, top) in [(above, true), (below, false)] {
        let Some((a, b)) = n else { continue };
        // The square and the arc's centre, against the top or bottom edge.
        let mut fillet = |x: f32, rad: f32, cx: f32| {
            let sy = if top { r.y } else { r.y + r.h - rad };
            let cy = if top { r.y + rad } else { r.y + r.h - rad };
            out.push((Rect::new(x, sy, rad, rad), (cx, cy), rad));
        };
        // Past the end: right of it.
        if a < x1 - 0.5 && b > x1 + 0.5 {
            let rad = max.min(b - x1);
            fillet(x1, rad, x1 + rad);
        }
        // Before the start: left of it.
        if a < x0 - 0.5 && b > x0 + 0.5 {
            let rad = max.min(x0 - a);
            fillet(x0 - rad, rad, x0 - rad);
        }
    }
    out
}

/// Fill a selection's row (D-245), rounding the corners asked for (top
/// left, top right, bottom left, bottom right). Mixed corners draw a
/// quarter at a time, split on device pixels so the quarters meet exactly.
fn fill_selection(
    scene: &mut oxide_render::Scene,
    r: Rect,
    round: [bool; 4],
    color: Color,
    s: f32,
) {
    let radius = SELECTION_RADIUS.min(r.w / 2.0).min(r.h / 2.0);
    let quad = |rounded: bool| {
        let q = Quad::fill(r, color);
        if rounded { q.rounded(radius) } else { q }
    };
    if round.iter().all(|&c| c == round[0]) {
        scene.quad(quad(round[0]));
        return;
    }
    let mx = ((r.x + r.w / 2.0) * s).round() / s;
    let my = ((r.y + r.h / 2.0) * s).round() / s;
    let (right, bottom) = (r.x + r.w, r.y + r.h);
    let quarters = [
        Rect::new(r.x, r.y, mx - r.x, my - r.y),
        Rect::new(mx, r.y, right - mx, my - r.y),
        Rect::new(r.x, my, mx - r.x, bottom - my),
        Rect::new(mx, my, right - mx, bottom - my),
    ];
    for (q, rounded) in quarters.into_iter().zip(round) {
        scene.quad(quad(rounded).clip(q));
    }
}

/// Safe write (S21, IntelliJ's "Use safe write"): saving writes a
/// temporary file beside the file and renames it over, so a failure part
/// way (a full disk, a crash) never leaves the file half written. On by
/// default; the workbench sets it from the settings.
static SAFE_WRITE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_safe_write(on: bool) {
    SAFE_WRITE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Write `bytes` to `path` through a temporary file renamed over it,
/// keeping the file's permissions; a symbolic link's target is written,
/// not the link. Where the folder can't take a new file, written in
/// place instead.
pub fn write_safely(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return std::fs::write(path, bytes);
    };
    let tmp = dir.join(format!(".{}.oxide-save~", name.to_string_lossy()));
    let attempt = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        if let Ok(m) = std::fs::metadata(&target) {
            std::fs::set_permissions(&tmp, m.permissions())?;
        }
        std::fs::rename(&tmp, &target)
    })();
    match attempt {
        Ok(()) => Ok(()),
        Err(_) => {
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(&target, bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    /// Safe write (S21): the file replaced whole, its mode kept, a link's
    /// target written and the link left alone, no temporary file left.
    #[test]
    fn safe_write_replaces_the_file_and_keeps_links() {
        let dir = std::env::temp_dir().join(format!("oxide-safe-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o750)).unwrap();
        }
        super::write_safely(&f, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&f).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o750);
            let link = dir.join("link.txt");
            std::os::unix::fs::symlink(&f, &link).unwrap();
            super::write_safely(&link, b"through the link").unwrap();
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(std::fs::read_to_string(&f).unwrap(), "through the link");
        }
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with("~"))
            .collect();
        assert!(left.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    fn editor(text: &str) -> EditorView {
        let mut e = EditorView::new(text, None, Box::new(|_| Vec::new()));
        e.bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        e.char_w = 8.0;
        e
    }

    /// No thumb while the text fits (D-344), though an editor can still
    /// scroll past its end; one once it doesn't, or once scrolled.
    #[test]
    fn the_thumb_shows_only_when_the_text_overflows_or_is_scrolled() {
        let mut e = editor("a\nb\nc\n");
        assert!(e.max_scroll_y() == 0.0 || e.scroll_past_end);
        assert!(!e.shows_thumb(), "3 lines in 600 px");
        e.scroll_y = 10.0;
        assert!(e.shows_thumb(), "scrolled past its end");
        let mut long = editor(&"line\n".repeat(200));
        assert!(long.shows_thumb(), "200 lines");
        long.scroll_y = 0.0;
        assert!(long.shows_thumb());
    }

    #[test]
    fn a_shared_view_follows_edits_and_repaints() {
        let mut a = editor("fn main() {}\nlet x = 1;\n");
        let mut b = a.share(Box::new(|_| Vec::new()));
        b.buffer.set_caret(b.buffer.line_col_to_char(1, 4), false);
        assert!(b.sync_shared().is_empty(), "nothing changed yet");
        a.buffer.set_caret(0, false);
        a.buffer.insert("// ");
        assert_eq!(b.sync_shared().len(), 1, "repaints after an edit elsewhere");
        assert_eq!(b.buffer.line(0), "// fn main() {}");
        assert_eq!(b.buffer.char_to_line_col(b.buffer.caret()), (1, 4));
        assert!(b.is_dirty());
        // Hints present when the view was made come with it.
        a.set_inlays(vec![Inlay {
            at: 3,
            label: ": u8".into(),
            before_next: false,
            pad_left: false,
            pad_right: false,
        }]);
        let c = a.share(Box::new(|_| Vec::new()));
        assert_eq!(c.inlays.len(), 1);
        a.buffer.mark_saved();
        assert!(!b.is_dirty(), "saved through the other view");
    }

    #[test]
    fn moves_within_a_line_count_as_visible_changes() {
        // D-067: the change snapshot tracked lines only, so a horizontal
        // caret move or a selection along one line repainted nothing.
        let mut e = editor("let value = 42;\n");
        let before = e.state();
        e.command(&oxide_ui::kit::actions::MOVE_RIGHT);
        assert!(e.state() != before, "caret moved within the line");
        let before = e.state();
        e.command(&oxide_ui::kit::actions::MOVE_RIGHT_SEL);
        assert!(e.state() != before, "selection grew within the line");
        let before = e.state();
        e.command(&oxide_ui::kit::actions::MOVE_RIGHT_SEL);
        assert!(e.state() != before, "selection grew again on the same line");
    }

    /// Folding defaults (S21): applied once, not over remembered folds,
    /// and never around the caret.
    #[test]
    fn default_folds_apply_once() {
        let text: String = (0..12).map(|i| format!("line {i}\n")).collect();
        let mut e = EditorView::new(&text, None, Box::new(|_| Vec::new()));
        e.fold_by_default(&[(0, 2), (5, 8)]);
        assert_eq!(e.collapsed_lines(), [(0, 2), (5, 8)]);
        // Once: later ranges don't fold again.
        e.expand_all();
        e.fold_by_default(&[(0, 2)]);
        assert!(e.collapsed_lines().is_empty());
        // Remembered folds stand for them; the caret's range stays open.
        let mut e = EditorView::new(&text, None, Box::new(|_| Vec::new()));
        e.restore_folds(vec![(5, 8)]);
        e.fold_by_default(&[(0, 2)]);
        assert!(e.collapsed_lines().is_empty());
        let mut e = EditorView::new(&text, None, Box::new(|_| Vec::new()));
        let at = e.buffer.line_col_to_char(6, 0);
        e.buffer.set_caret(at, false);
        e.fold_by_default(&[(0, 2), (5, 8)]);
        assert_eq!(e.collapsed_lines(), [(0, 2)]);
    }

    /// The caret's blink starts again after a command the editor carries
    /// out, not after one it only passes on, as a tool window's toggle
    /// reaching the focused editor first (D-1141).
    #[test]
    fn only_commands_it_carries_out_restart_the_blink() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("abc\ndef\n");
        tree.set_focus(Some(id));
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 2.0, &mut ts);
        let epoch = |tree: &mut oxide_ui::kit::WidgetTree| {
            tree.get_mut_quiet::<EditorView>(id).unwrap().blink_epoch
        };
        let before = epoch(&mut tree);
        std::thread::sleep(std::time::Duration::from_millis(5));
        tree.perform_action(&Action::new("toolwindow.project"));
        assert_eq!(epoch(&mut tree), before, "passed on: blinking as it was");
        tree.perform_action(&MOVE_RIGHT);
        assert!(epoch(&mut tree) > before, "moved: solid again");
    }

    /// Focus Gutter (S21): the keys move among the gutter's icons, Enter
    /// clicks one, Esc and other keys go back to the text.
    #[test]
    fn the_keyboard_moves_through_the_gutter() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("a\nb\nc\nd\ne\n");
        tree.set_focus(Some(id));
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((400.0, 300.0), 2.0, &mut ts);
        let icon = oxide_ui::icons::bookmark().clone();
        {
            let e = tree.get_mut::<EditorView>(id).unwrap();
            e.set_gutter_markers(vec![
                (1, icon.clone()),
                (1, icon.clone()),
                (3, icon.clone()),
            ]);
            e.set_gutter_marker_tips(vec![((3, 0), "Run 'main'".into())]);
        }
        let focus = |tree: &mut oxide_ui::kit::WidgetTree| {
            tree.get_mut::<EditorView>(id).unwrap().gutter_focus()
        };
        tree.perform_action(&FOCUS_GUTTER);
        assert_eq!(focus(&mut tree), Some((1, 0)));
        tree.perform_action(&MOVE_RIGHT);
        assert_eq!(focus(&mut tree), Some((1, 1)));
        tree.perform_action(&MOVE_RIGHT);
        assert_eq!(focus(&mut tree), Some((1, 1)), "the line's last");
        tree.perform_action(&MOVE_DOWN);
        assert_eq!(focus(&mut tree), Some((3, 0)));
        assert_eq!(
            tree.get_mut::<EditorView>(id)
                .unwrap()
                .gutter_focus_text()
                .as_deref(),
            Some("Run 'main' (line 4)")
        );
        tree.perform_action(&MOVE_UP);
        assert_eq!(focus(&mut tree), Some((1, 0)));
        tree.perform_action(&MOVE_DOWN);
        tree.perform_action(&INSERT_NEWLINE);
        assert_eq!(focus(&mut tree), None);
        assert_eq!(
            tree.get_mut::<EditorView>(id).unwrap().take_marker_clicks(),
            [(3, 0)]
        );
        // Esc leaves; the caret didn't move.
        tree.perform_action(&FOCUS_GUTTER);
        tree.perform_action(&CANCEL);
        assert_eq!(focus(&mut tree), None);
        assert_eq!(tree.get_mut::<EditorView>(id).unwrap().buffer.caret(), 0);
    }

    /// The caret's line is highlighted in a document and in a console, not
    /// in a box to type in.
    #[test]
    fn a_text_box_has_no_line_highlight() {
        let new = || EditorView::new("ab\ncd", None, Box::new(|_| Vec::new()));
        for (view, highlighted) in [
            (new(), true),
            (new().plain("").read_only(), true),
            (new().plain("Commit Message"), false),
        ] {
            let mut tree = oxide_ui::kit::WidgetTree::new();
            let id = tree.add(view);
            tree.set_root(id);
            tree.set_focus(Some(id));
            let mut text = oxide_render::TextSystem::new();
            tree.layout((800.0, 600.0), 1.0, &mut text);
            let mut scene = oxide_render::Scene::new(1.0);
            tree.paint(&mut scene, &mut text);
            let line = theme::CURRENT_LINE.get();
            assert_eq!(scene.quads().any(|q| q.background == line), highlighted);
        }
    }

    /// A smooth mouse wheel's tiny deltas scroll the editor: the pixel
    /// snapping used to round every slow step away (D-140).
    #[test]
    fn small_wheel_deltas_scroll() {
        let text: String = (0..500).map(|i| format!("{i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let mut paint_text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(2.0);
        tree.layout((800.0, 600.0), 2.0, &mut paint_text);
        tree.paint(&mut scene, &mut paint_text);
        let f = tree.frame(id);
        for _ in 0..10 {
            tree.scroll((f.x + 100.0, f.y + 100.0), 0.0, 4.0, false);
            for _ in 0..12 {
                tree.update(1.0 / 120.0);
            }
        }
        while tree.update(1.0 / 120.0) {}
        let y = tree.get_mut_quiet::<EditorView>(id).unwrap().scroll_y;
        assert!(
            (y - 60.0).abs() <= 1.0,
            "ten 4 px wheel events ≈ 60 px, got {y}"
        );
    }

    #[test]
    fn the_thumb_ends_with_the_track_at_the_last_scroll_position() {
        let text: String = (0..500).map(|i| format!("{i}\n")).collect();
        let mut e = editor(&text);
        let track = e.track_rect();
        let (y, h) = e.thumb(track);
        assert_eq!(y, track.y + SCROLLBAR_PAD, "at the top, padded");
        assert!(h >= 24.0 && h < track.h);
        e.scroll_by(0.0, 1e9);
        assert_eq!(e.scroll_y, e.max_scroll_y(), "scrolled as far as it goes");
        let (y, h) = e.thumb(track);
        assert!(
            (y + h - (track.y + track.h - SCROLLBAR_PAD)).abs() < 0.01,
            "ends with the track, padded"
        );
    }

    /// A log's view stops with its last line at the bottom (D-182); code
    /// scrolls on until the last line is in the middle.
    #[test]
    fn without_scroll_past_end_the_last_line_stops_at_the_bottom() {
        let text: String = (0..100).map(|i| format!("{i}\n")).collect();
        let mut code = editor(&text);
        let mut log = editor(&text).no_scroll_past_end();
        log.bounds = code.bounds;
        for e in [&mut code, &mut log] {
            e.scroll_by(0.0, 1e9);
        }
        let all = 101.0 * code.line_h;
        assert_eq!(
            log.scroll_y,
            all - log.bounds.h,
            "the last line at the bottom"
        );
        assert_eq!(
            code.scroll_y,
            all - code.bounds.h / 2.0,
            "code goes past it"
        );
        let few = editor("a\nb\n").no_scroll_past_end();
        assert_eq!(few.max_scroll_y(), 0.0, "nothing to scroll when it fits");
    }

    /// A view two lines tall (the agent prompt, D-272) keeps the caret in
    /// sight without the scroll flipping between the top and the end on
    /// each reveal (D-277).
    #[test]
    fn a_two_line_view_reveals_the_caret_steadily() {
        let mut e = editor("one\ntwo\nthree\nfour").no_scroll_past_end();
        e.bounds.h = 2.0 * e.line_h;
        let end = e.buffer.len_chars();
        e.buffer.set_caret(end, false);
        e.reveal_caret();
        let first = e.scroll_y;
        assert_eq!(first, e.max_scroll_y(), "the last line in sight");
        for _ in 0..3 {
            e.reveal_caret();
            assert_eq!(e.scroll_y, first, "it stays");
        }
        e.buffer.set_caret(0, false);
        e.reveal_caret();
        assert_eq!(e.scroll_y, 0.0, "the first line in sight");
        e.reveal_caret();
        assert_eq!(e.scroll_y, 0.0, "it stays");
    }

    /// Debug values in parts (S22): a click on one reports its
    /// expression; a click past them is a click in the text.
    /// CamelHumps (S23): the setting moves by humps, the "Different
    /// Mode" actions do the other, and a double-click selects a hump.
    #[test]
    fn camel_humps_moves_and_double_click() {
        use oxide_ui::kit::WidgetTree;
        use oxide_ui::kit::actions::*;
        use winit::event::MouseButton;
        let (mut tree, id) = in_tree("parseHttpRequest\n");
        set_camel_humps(false, true);
        tree.perform_action(&MOVE_WORD_RIGHT_HUMPS);
        let caret =
            |tree: &mut WidgetTree| tree.get_mut_quiet::<EditorView>(id).unwrap().buffer.caret();
        assert_eq!(caret(&mut tree), 5, "the other mode: by humps");
        tree.perform_action(&MOVE_WORD_RIGHT);
        assert_eq!(caret(&mut tree), 16, "the setting off: the whole word");
        set_camel_humps(true, true);
        tree.perform_action(&MOVE_WORD_LEFT);
        assert_eq!(caret(&mut tree), 9);
        tree.perform_action(&MOVE_WORD_LEFT_HUMPS);
        assert_eq!(caret(&mut tree), 0, "the other mode: the whole word");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let r = e.char_rect(10);
        let at = (r.x + 1.0, r.y + r.h / 2.0);
        tree.mouse_down(at, MouseButton::Left, 2);
        tree.mouse_up(at, MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.selected_text(), "Request");
        set_camel_humps(false, true);
    }

    #[test]
    fn a_debug_values_part_is_clicked() {
        use winit::event::MouseButton;
        let (mut tree, id) = in_tree("let a = 1;\nlet b = 2;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let rects = e.set_debug_value_parts(vec![DebugValue {
            line: 0,
            parts: vec![
                ValuePart {
                    text: "a: 1".into(),
                    expr: "a".into(),
                    changed: false,
                },
                ValuePart {
                    text: "b: 2".into(),
                    expr: "b".into(),
                    changed: true,
                },
            ],
        }]);
        assert!(!rects.is_empty());
        let end = e.char_rect(e.buffer.line_col_to_char(0, usize::MAX));
        let cw = e.char_w;
        // "a: 1" starts 3 columns after the text; "b: 2" 4 + 3 after that.
        let b_x = end.x + (3.0 + 4.0 + 3.0 + 1.0) * cw;
        tree.mouse_down((b_x, end.y + end.h / 2.0), MouseButton::Left, 1);
        tree.mouse_up((b_x, end.y + end.h / 2.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let clicks = e.take_value_clicks();
        assert_eq!(clicks.len(), 1);
        assert_eq!(clicks[0].0, "b");
        // Past them: the text's.
        let past = end.x + 40.0 * cw;
        tree.mouse_down((past, end.y + end.h / 2.0), MouseButton::Left, 1);
        tree.mouse_up((past, end.y + end.h / 2.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.take_value_clicks().is_empty());
    }

    /// A selection dragged (S22): let go in the text, it moves there (one
    /// undo step); let go outside the text, it's the owner's; pressed and
    /// let go, the caret goes there.
    #[test]
    fn a_selection_drags() {
        use winit::event::MouseButton;
        let (mut tree, id) = in_tree("alpha beta gamma\nsecond line\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_selections(&[Selection {
            anchor: 6,
            head: 10,
        }]);
        let at = |e: &EditorView, c: usize| {
            let r = e.char_rect(c);
            (r.x + 1.0, r.y + r.h / 2.0)
        };
        let (from, to) = (at(e, 7), at(e, 17 + 7));
        tree.mouse_down(from, MouseButton::Left, 1);
        tree.mouse_moved(to);
        tree.mouse_up(to, MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.text(), "alpha  gamma\nsecond betaline\n");
        assert_eq!(e.buffer.selected_text(), "beta");
        e.buffer.undo();
        assert_eq!(e.buffer.text(), "alpha beta gamma\nsecond line\n");
        // Out of the text: the owner's.
        e.buffer.set_selections(&[Selection { anchor: 0, head: 5 }]);
        let from = at(e, 1);
        let out = (e.bounds.x + e.bounds.w + 40.0, from.1);
        tree.mouse_down(from, MouseButton::Left, 1);
        tree.mouse_moved(out);
        tree.mouse_up(out, MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let version = e.buffer.version();
        assert_eq!(
            e.take_text_drops(),
            [TextDrop {
                text: "alpha".into(),
                at: out,
                copy: false,
                range: 0..5,
                version,
            }]
        );
        assert_eq!(
            e.buffer.text(),
            "alpha beta gamma\nsecond line\n",
            "unchanged"
        );
        // Pressed and let go: a caret.
        e.buffer.set_selections(&[Selection { anchor: 0, head: 5 }]);
        let from = at(e, 2);
        tree.mouse_down(from, MouseButton::Left, 1);
        tree.mouse_up(from, MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.buffer.sel.is_empty());
        assert_eq!(e.buffer.caret(), 2);
        // Dropped here from another editor (S23): inserted and selected.
        let to = at(e, 6);
        assert!(e.drop_text(to, "new "));
        assert_eq!(e.buffer.text(), "alpha new beta gamma\nsecond line\n");
        assert_eq!(e.buffer.selected_text(), "new ");
        assert!(!e.drop_text(out, "x"), "not over the text");
        // Drag and drop off (S23): a press in the selection selects anew.
        set_text_drag(false);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_selections(&[Selection { anchor: 0, head: 5 }]);
        let from = at(e, 1);
        let to = at(e, 3);
        tree.mouse_down(from, MouseButton::Left, 1);
        tree.mouse_moved(to);
        tree.mouse_up(to, MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.selected_text(), "lp");
        assert_eq!(e.buffer.text(), "alpha new beta gamma\nsecond line\n");
        set_text_drag(true);
    }

    /// A breakpoint's dot dragged (S22): moved where it's let go, ⌥ a
    /// copy; pressed and let go, a click on its number.
    #[test]
    fn a_breakpoint_drags() {
        use winit::event::MouseButton;
        let text: String = (0..20).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_breakpoints(vec![BreakpointMark {
            id: 1,
            line: 2,
            kind: BreakpointKind::Line,
        }]);
        let (r2, r6) = (e.row_rect(2), e.row_rect(6));
        let x = e.bounds.x + 10.0;
        tree.mouse_down((x, r2.y + r2.h / 2.0), MouseButton::Left, 1);
        tree.mouse_moved((x, r6.y + r6.h / 2.0));
        tree.mouse_up((x, r6.y + r6.h / 2.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.take_breakpoint_moves(), [(2, 6, false)]);
        assert!(e.take_gutter_clicks().is_empty());
        tree.mouse_down((x, r2.y + r2.h / 2.0), MouseButton::Left, 1);
        tree.mouse_up((x, r2.y + r2.h / 2.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.take_breakpoint_moves().is_empty());
        assert_eq!(e.take_gutter_clicks().len(), 1);
    }

    /// The execution line's number dragged (S22): the line let go on is
    /// the owner's to set the execution point to; pressed without moving,
    /// it's a click on its number as any (a breakpoint).
    #[test]
    fn the_execution_line_drags() {
        use winit::event::MouseButton;
        let text: String = (0..20).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_execution_line(Some(3));
        let row = |e: &EditorView, l: usize| e.row_rect(l);
        let r3 = row(e, 3);
        let r7 = row(e, 7);
        let x = e.bounds.x + 10.0;
        tree.mouse_down((x, r3.y + r3.h / 2.0), MouseButton::Left, 1);
        tree.mouse_moved((x, r7.y + r7.h / 2.0));
        tree.mouse_up((x, r7.y + r7.h / 2.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.take_execution_moves(), [7]);
        assert!(e.take_gutter_clicks().is_empty());
        // Pressed and let go: a click.
        tree.mouse_down((x, r3.y + r3.h / 2.0), MouseButton::Left, 1);
        tree.mouse_up((x, r3.y + r3.h / 2.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.take_execution_moves().is_empty());
        assert_eq!(e.take_gutter_clicks().len(), 1);
    }

    /// The scrollbar drags (D-146): grabbed thumbs follow the mouse,
    /// keeping where they were grabbed; a press elsewhere in the track
    /// centres the thumb there. The caret doesn't move.
    #[test]
    fn the_scrollbar_thumb_drags() {
        use winit::event::MouseButton;
        let text: String = (0..1000).map(|i| format!("{i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let track = e.track_rect();
        let (top, h) = e.thumb(track);
        let max = e.max_scroll_y();
        let x = track.x + track.w / 2.0;
        // Grab the thumb 5 px down; move 100 px.
        tree.mouse_down((x, top + 5.0), MouseButton::Left, 1);
        tree.mouse_moved((x, top + 105.0));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let room = track.h - 2.0 * SCROLLBAR_PAD - h;
        assert!(
            (e.scroll_y - 100.0 / room * max).abs() <= 1.0,
            "{}",
            e.scroll_y
        );
        assert_eq!(e.buffer.caret(), 0, "the caret stays");
        let (moved, _) = e.thumb(track);
        assert!((moved - (top + 100.0)).abs() <= 1.0);
        // Past the end: as far as it goes.
        tree.mouse_moved((x, track.y + track.h + 50.0));
        tree.mouse_up((x, track.y + track.h + 50.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.scroll_y, e.snap(max));
        // A press in the track centres the thumb on it.
        let mid = track.y + track.h / 2.0;
        tree.mouse_down((x, mid), MouseButton::Left, 1);
        tree.mouse_up((x, mid), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let (top, h) = e.thumb(track);
        assert!((top + h / 2.0 - mid).abs() <= 1.0);
    }

    #[test]
    #[ignore]
    fn minimap_cost() {
        let text: String = (0..100_000)
            .map(|i| {
                format!("    let value_{i} = compute(input, {i}) + other_thing(limit); // note\n")
            })
            .collect();
        for on in [false, true] {
            let mut tree = oxide_ui::kit::WidgetTree::new();
            let id = tree.add(EditorView::new(
                &text,
                None,
                Box::new(|line: &str| vec![(4..7.min(line.len()), Color::hex(0xcc7832))]),
            ));
            tree.set_root(id);
            let mut ts = oxide_render::TextSystem::new();
            let mut scene = oxide_render::Scene::new(2.0);
            tree.layout((1400.0, 900.0), 2.0, &mut ts);
            tree.get_mut::<EditorView>(id).unwrap().set_minimap(on);
            scene.clear(2.0);
            tree.paint(&mut scene, &mut ts);
            let t = std::time::Instant::now();
            for _ in 0..300 {
                tree.scroll((400.0, 400.0), 0.0, 20.0, true);
                tree.layout((1400.0, 900.0), 2.0, &mut ts);
                scene.clear(2.0);
                tree.paint(&mut scene, &mut ts);
            }
            eprintln!(
                "minimap {on}: {:.3} ms per scroll frame",
                t.elapsed().as_secs_f64() * 1000.0 / 300.0
            );
        }
    }

    /// The minimap (D-147): blocks are runs of non-blank characters of
    /// one colour; it takes a column from the text; its slider drags.
    #[test]
    fn the_minimap() {
        use winit::event::MouseButton;
        let red = Color::hex(0xff0000);
        let runs = EditorView::mini_runs_of("  let x = 1;", &[(2..5, SpanStyle::from(red))]);
        assert_eq!(
            runs.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(),
            [(2, 3), (6, 1), (8, 1), (10, 2)]
        );
        assert_eq!(runs[0].2, red);
        let text: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        let wide = e.text_rect().w;
        e.set_minimap(true);
        assert_eq!(e.text_rect().w, wide - MINIMAP_W);
        let m = e.minimap_rect();
        let (top, _) = e.mini_slider();
        assert_eq!(top, m.y, "at the top");
        // Drag the slider 100 px: the view follows; it stays under the mouse.
        let x = m.x + m.w / 2.0;
        tree.mouse_down((x, top + 4.0), MouseButton::Left, 1);
        tree.mouse_moved((x, top + 104.0));
        tree.mouse_up((x, top + 104.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.scroll_y > 0.0);
        let (moved, _) = e.mini_slider();
        assert!((moved - (top + 100.0)).abs() <= 1.0, "{moved}");
        assert_eq!(e.buffer.caret(), 0, "the caret stays");
        // The minimap scrolls too, so the last line shows at the end.
        e.scroll_by(0.0, 1e9);
        let last = m.y + e.buffer.line_count() as f32 * MINI_LINE - e.mini_scroll();
        assert!((last - (m.y + m.h)).abs() < 0.5, "{last}");
    }

    #[test]
    fn no_horizontal_scroll_when_lines_fit() {
        let mut e = editor("short\nlines\n");
        e.scroll_by(500.0, 0.0);
        assert_eq!(e.scroll_x, 0.0);
    }

    #[test]
    fn horizontal_scroll_stops_past_the_longest_line() {
        let long = "x".repeat(200); // 1600 px at 8 px/char
        let mut e = editor(&format!("short\n{long}\n"));
        e.scroll_by(10_000.0, 0.0);
        let max = e.max_scroll_x();
        assert_eq!(e.scroll_x, max);
        // The end of the longest line (plus margin) sits at the right edge.
        let visible = e.text_viewport_width();
        assert!((max + visible - (200.0 + 2.0) * 8.0).abs() < 0.01);
        // Deleting the long line removes horizontal scrolling on next clamp.
        e.buffer.select_line(1);
        e.buffer.insert("");
        e.scroll_by(1.0, 0.0);
        assert_eq!(e.scroll_x, 0.0);
    }

    #[test]
    fn moving_the_caret_scrolls_it_into_view_horizontally() {
        use oxide_ui::kit::actions::*;
        let long = "x".repeat(300);
        let (mut tree, id) = in_tree(&format!("{long}\n"));
        let mut text = oxide_render::TextSystem::new();
        let visible = {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            e.text_viewport_width()
        };
        for _ in 0..300 {
            tree.perform_action(&MOVE_RIGHT);
            tree.layout((800.0, 600.0), 1.0, &mut text);
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            let x = e.buffer.caret() as f32 * e.char_w - e.scroll_x;
            assert!(
                (0.0..=visible).contains(&x),
                "caret at {} is {x} px into a {visible} px view (scroll {})",
                e.buffer.caret(),
                e.scroll_x
            );
        }
    }

    #[test]
    fn inlay_hints_drawn_on_a_row_follow_edits() {
        let (mut tree, id) = in_tree("let a = 1;\nlet b = 2;\n");
        let e = tree.get_mut::<EditorView>(id).unwrap();
        e.set_inlays(vec![Inlay {
            at: 16, // after `let b` on the second line
            label: ": i32".into(),
            before_next: false,
            pad_left: false,
            pad_right: false,
        }]);
        assert!(e.display(0).is_empty());
        assert_eq!(e.display(1).text, "let b: i32 = 2;");
        // A line inserted above moves it a row down (the index is per
        // text version).
        e.buffer.set_caret(0, false);
        e.buffer.insert("// hi\n");
        assert!(e.display(1).is_empty(), "not where it was");
        assert_eq!(e.display(2).text, "let b: i32 = 2;");
    }

    #[test]
    fn inlay_hints_before_the_caret_count_when_revealing_it() {
        use oxide_ui::kit::actions::*;
        // 90 chars fit the 800 px editor; a 30-char hint pushes the end out.
        let line = "y".repeat(90);
        let (mut tree, id) = in_tree(&format!("{line}\n"));
        let mut text = oxide_render::TextSystem::new();
        tree.get_mut::<EditorView>(id)
            .unwrap()
            .set_inlays(vec![Inlay {
                at: 10,
                label: ": ".to_string() + &"T".repeat(28),
                before_next: false,
                pad_left: false,
                pad_right: false,
            }]);
        tree.layout((800.0, 600.0), 1.0, &mut text);
        tree.perform_action(&MOVE_TO_END_OF_LINE);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let x = (90 + 30) as f32 * e.char_w - e.scroll_x;
        assert!(e.scroll_x > 0.0, "scrolled");
        assert!(
            x <= e.text_viewport_width(),
            "the caret, after the hint, is in view"
        );
    }

    #[test]
    fn no_hover_request_once_the_mouse_has_left_for_a_popup() {
        let (mut tree, id) = in_tree("alpha beta gamma\n");
        let pos = {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            let r = e.char_rect(7); // in "beta"
            (r.x + 2.0, r.y + 4.0)
        };
        tree.mouse_moved(pos);
        let later = Instant::now() + HOVER_DELAY * 2;
        {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            assert_eq!(e.hovered_word(), Some(6..10));
        }
        // Onto a popup over the editor: the editor hears MouseExited (as
        // when the mouse leaves the window).
        tree.mouse_left_window();
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.hover_request(later), None, "not for a word left behind");
        assert_eq!(e.hovered_word(), Some(6..10), "still known, for the popup");
        // Back over the word: it may ask.
        tree.mouse_moved(pos);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.hover_request(later), Some(6));
    }

    /// An editor as the root of a widget tree, focused, laid out.
    fn in_tree(text: &str) -> (oxide_ui::kit::WidgetTree, oxide_ui::kit::WidgetId) {
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let id = tree.add(EditorView::new(text, None, Box::new(|_| Vec::new())));
        tree.set_root(id);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.set_focus(Some(id));
        (tree, id)
    }

    /// Spoken words go in with the spaces they need, over the selection,
    /// and come into focus one after another, asking for frames only until
    /// they have.
    #[test]
    fn spoken_words_come_into_focus() {
        let (mut tree, id) = in_tree("Say: end");
        let mut text = oxide_render::TextSystem::new();
        let mut draw = |tree: &mut oxide_ui::kit::WidgetTree| {
            tree.layout((800.0, 600.0), 1.0, &mut text);
            tree.invalidate_all();
            tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        };
        draw(&mut tree);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        e.buffer.set_caret(5, false);
        assert!(e.insert_spoken(" Run the"));
        assert_eq!(e.buffer.text(), "Say: Run the end");
        assert!(e.insert_spoken(" tests"));
        assert_eq!(e.buffer.text(), "Say: Run the tests end");
        // Typed on: the word before keeps to itself.
        let spans: Vec<_> = e
            .arriving
            .iter()
            .map(|a| e.buffer.marker(a.marker).unwrap())
            .collect();
        assert_eq!(spans, [5..8, 9..12, 13..18]);
        assert!(e.arriving.windows(2).all(|w| w[0].begins < w[1].begins));
        let (now, first) = (Instant::now(), e.arriving[0].begins);
        let on = e.arriving_on(0..22, now);
        assert!(on[0].1 > on[2].1 && on[2].2 == theme::motion::WORD_BLUR);
        let on = e.arriving_on(0..22, first + theme::motion::WORD * 2);
        assert!(on.iter().all(|w| w.1 == 1.0 && w.2 == 0.0));
        draw(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.arriving_due.is_some());
        // Later: one last frame, then none.
        for a in &mut e.arriving {
            a.begins = now.checked_sub(theme::motion::WORD * 2).unwrap();
        }
        for _ in 0..2 {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            assert_eq!(e.arriving.len(), 3);
            e.arriving_due = Some(now);
            draw(&mut tree);
        }
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.arriving.is_empty() && e.arriving_due.is_none());
        // Nothing before the caret: no space; over what's selected.
        e.select_range(0..e.buffer.len_chars());
        assert!(e.insert_spoken(" Hello"));
        assert_eq!(e.buffer.text(), "Hello");
        assert!(e.insert_spoken(" world."));
        assert_eq!(e.buffer.text(), "Hello world.");
    }

    /// Tables (D-1092): their cells lined up as drawn, a row of column
    /// markers over each, a row marker before each row; a marker's click is
    /// the owner's, with the caret for its cell, and moves no caret; text
    /// typed wider lines the other rows up again.
    #[test]
    fn tables_line_up_with_markers() {
        let (mut tree, id) = in_tree("x\n| a | bb |\n|---|---|\n| ccc | d |\ny\n");
        let mut text = oxide_render::TextSystem::new();
        // As Markdown's finder would: rooms between pipes, the second
        // line the delimiter's.
        let finder: table::TableFinder = std::sync::Arc::new(|rope: &ropey::Rope| {
            let mut out = Vec::new();
            let lines: Vec<String> = rope.lines().map(|l| l.to_string()).collect();
            let rooms = |l: &str| -> Vec<TableCell> {
                let pipes: Vec<usize> = l
                    .chars()
                    .enumerate()
                    .filter(|(_, c)| *c == '|')
                    .map(|(i, _)| i)
                    .collect();
                pipes
                    .windows(2)
                    .map(|w| TableCell {
                        room: w[0] + 1..w[1],
                        align: CellAlign::Left,
                    })
                    .collect()
            };
            if lines.len() > 3 {
                out.push(TextTable {
                    first_line: 1,
                    rows: (1..4)
                        .map(|i| TableRow {
                            cells: rooms(&lines[i]),
                            rule: i == 2,
                        })
                        .collect(),
                });
            }
            out
        });
        let on = TableOptions {
            align: true,
            markers: true,
        };
        {
            let e = tree.get_mut::<EditorView>(id).unwrap();
            assert!(e.set_tables(Some(finder.clone()), on));
            assert!(!e.set_tables(Some(finder.clone()), on), "the same again");
            assert_eq!(e.display(1).text, " | a   | bb |");
            assert_eq!(e.display(2).text, " |-----|----|", "dashes, no marker");
            assert_eq!(e.display(3).text, " | ccc | d  |");
            assert_eq!(e.row_count(), 7, "six lines and the markers' row");
            assert_eq!(e.row_of(1), 2);
        }
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.invalidate_all();
        tree.paint(&mut scene, &mut text);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let caret = e.buffer.caret();
        // The second column's marker, over `bb`.
        let laid = e.tables().unwrap();
        let (_, r) = e.column_marker_rects(&laid, 1)[1];
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let clicks = e.take_table_clicks();
        assert_eq!(clicks.len(), 1);
        assert_eq!(clicks[0].marker, TableMarker::Column(1));
        assert_eq!(clicks[0].first_line, 1);
        assert_eq!(e.buffer.rope().char(clicks[0].caret), 'b');
        assert_eq!(e.buffer.caret(), caret, "no caret moved");
        // The last row's marker.
        let r = e.row_marker_rect(&laid, 3).unwrap();
        let at = (r.x + 2.0, r.y + r.h / 2.0);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        tree.mouse_up(at, winit::event::MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let clicks = e.take_table_clicks();
        assert_eq!(clicks[0].marker, TableMarker::Row(2));
        assert_eq!(e.buffer.rope().char(clicks[0].caret), 'c');
        // `a` typed longer: the other rows pad out to it.
        let at = e.buffer.rope().line_to_char(1) + 3;
        e.buffer.set_caret(at, false);
        e.buffer.insert("aaaa");
        assert_eq!(e.display(3).text, " | ccc   | d  |");
        // Off: the text as it is, no markers' row.
        assert!(e.set_tables(None, on));
        assert_eq!(e.display(1).text, "");
        assert_eq!(e.row_count(), 6);
    }

    /// Soft wrap leaves a table's rows whole (D-1096), lined up or not,
    /// and the view scrolls sideways as far as the widest; a table gone
    /// wraps again.
    #[test]
    fn soft_wrap_leaves_tables_whole() {
        let prose = "word ".repeat(60);
        let row = format!("| {} | b |", "a".repeat(200));
        let (mut tree, id) = in_tree(&format!("{prose}\n{row}\n|---|---|\n| c | d |\n"));
        // Every run of lines starting with a pipe, the second its
        // delimiter.
        let finder: table::TableFinder = std::sync::Arc::new(|rope: &ropey::Rope| {
            let lines: Vec<String> = rope.lines().map(|l| l.to_string()).collect();
            let mut out: Vec<TextTable> = Vec::new();
            for (i, l) in lines.iter().enumerate() {
                if !l.starts_with('|') {
                    continue;
                }
                let pipes: Vec<usize> = l
                    .chars()
                    .enumerate()
                    .filter(|(_, c)| *c == '|')
                    .map(|(i, _)| i)
                    .collect();
                let cells = pipes
                    .windows(2)
                    .map(|w| TableCell {
                        room: w[0] + 1..w[1],
                        align: CellAlign::Left,
                    })
                    .collect();
                match out.last_mut() {
                    Some(t) if t.first_line + t.rows.len() == i => {
                        let rule = t.rows.len() == 1;
                        t.rows.push(TableRow { cells, rule });
                    }
                    _ => out.push(TextTable {
                        first_line: i,
                        rows: vec![TableRow { cells, rule: false }],
                    }),
                }
            }
            out
        });
        let mut text = oxide_render::TextSystem::new();
        let paint = |tree: &mut oxide_ui::kit::WidgetTree, text: &mut oxide_render::TextSystem| {
            tree.layout((800.0, 600.0), 1.0, text);
            tree.invalidate_all();
            tree.paint(&mut oxide_render::Scene::new(1.0), text);
        };
        for options in [
            TableOptions::default(),
            TableOptions {
                align: true,
                markers: true,
            },
        ] {
            {
                let e = tree.get_mut::<EditorView>(id).unwrap();
                e.set_tables(Some(finder.clone()), options);
                if !e.soft_wrap() {
                    e.set_soft_wrap(true);
                }
            }
            paint(&mut tree, &mut text);
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            let w = e.wrap.clone().unwrap();
            assert!(!w.breaks(0).is_empty(), "prose wraps");
            assert!(w.breaks(1).is_empty(), "the table's row doesn't");
            assert!(e.max_scroll_x() > 0.0, "scrolls to the table's end");
            assert_eq!(e.scroll_x, 0.0);
        }
        // The caret at the wide row's end: the view scrolls to it; back
        // in the prose, to the left again.
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let end = e.buffer.rope().line_to_char(2) - 1;
        e.buffer.set_caret(end, false);
        e.reveal_caret();
        assert!(e.scroll_x > 0.0);
        e.buffer.set_caret(3, false);
        e.reveal_caret();
        assert_eq!(e.scroll_x, 0.0);
        // No table: the row wraps as text.
        let e = tree.get_mut::<EditorView>(id).unwrap();
        let at = e.buffer.rope().line_to_char(1);
        e.buffer.set_caret(at, false);
        e.buffer.insert("x");
        let end = e.buffer.rope().line_to_char(2);
        e.buffer.set_caret(end, false);
        e.buffer.insert("x");
        let end = e.buffer.rope().line_to_char(3);
        e.buffer.set_caret(end, false);
        e.buffer.insert("x");
        paint(&mut tree, &mut text);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.tables().unwrap().tables.is_empty());
        assert!(
            !e.wrap.as_ref().unwrap().breaks(1).is_empty(),
            "wraps again"
        );
        assert_eq!(e.max_scroll_x(), 0.0);
    }

    /// Hints over lines (D-481): a row before each hinted line's text,
    /// drawn from its indent; its row stays its text's; a click on a piece
    /// is the owner's and moves no caret; Down goes over it; edits above
    /// carry it along.
    #[test]
    fn hints_take_a_row_over_their_line() {
        let (mut tree, id) = in_tree("use x;\n\n    fn a() {}\nfn b() {}\n");
        let mut text = oxide_render::TextSystem::new();
        {
            let e = tree.get_mut::<EditorView>(id).unwrap();
            let part = |t: &str| HintPart {
                text: t.into(),
                icon: None,
            };
            let hints = vec![
                (2, vec![part("3 usages"), part("Ann Lee")]),
                (3, vec![part("no usages")]),
            ];
            assert_eq!(e.set_line_hints(hints.clone()), [e.bounds], "rows move");
            assert!(e.set_line_hints(hints).is_empty(), "the same again");
            assert_eq!(e.row_count(), 7, "five lines and two hint rows");
            assert_eq!((e.row_of(2), e.row_of(3)), (3, 5));
        }
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.invalidate_all();
        tree.paint(&mut scene, &mut text);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let spans = e.hint_spans.borrow().get(&2).cloned().unwrap();
        assert_eq!(spans.len(), 2);
        let (x, row_y) = (e.hint_x(2), e.bounds.y + 2.0 * e.line_h - e.scroll_y);
        assert!(x > e.text_x() + 3.0 * e.char_w, "from the line's indent");
        let on = (x + spans[1].0 + 2.0, row_y + e.line_h / 2.0);
        let caret = e.buffer.caret();
        tree.mouse_down(on, winit::event::MouseButton::Left, 1);
        tree.mouse_up(on, winit::event::MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.take_hint_clicks(), [(2, 1)], "the author's piece");
        // Resting on the hint row asks for no docs: it isn't the line
        // under it (D-484).
        let rest = (x + 0.5 * e.char_w, row_y + e.line_h / 2.0);
        tree.mouse_moved(rest);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.hovered_word(), None);
        assert_eq!(e.buffer.caret(), caret, "no caret moved");
        // Down from line 1 goes over the hint row to line 2.
        let at = e.buffer.rope().line_to_char(1);
        e.buffer.set_caret(at, false);
        tree.perform_action(&oxide_ui::kit::actions::MOVE_DOWN);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.char_to_line_col(e.buffer.caret()).0, 2);
        // A line typed above: the hints move with their lines.
        e.buffer.set_caret(0, false);
        e.buffer.insert("// new\n");
        assert_eq!(e.row_of(3), 4, "line 3 (was 2) under its hint row");
        assert_eq!(e.folded().hint_at(3).map(|h| h.0), Some(3));
    }

    /// A count that lands repaints its own row, and nothing when that's
    /// out of view: usages are counted beyond it, one by one, and each
    /// frame drawn in a window at rest takes the GPU driver's memory back
    /// (D-1798680518).
    #[test]
    fn a_hint_repaints_only_its_own_row_in_view() {
        let src: String = (0..200).map(|i| format!("fn f{i}() {{}}\n")).collect();
        let (mut tree, id) = in_tree(&src);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        let hints = |a: &str, b: &str| {
            [(1, a), (150, b)]
                .map(|(l, t)| {
                    let icon = None;
                    (
                        l,
                        vec![HintPart {
                            text: t.into(),
                            icon,
                        }],
                    )
                })
                .to_vec()
        };
        assert_eq!(e.set_line_hints(hints("", "")), [e.bounds], "rows move");
        assert!(!e.visible_lines().contains(&150));
        assert!(e.set_line_hints(hints("", "2 usages")).is_empty());
        let row = e.hint_row_rect(1);
        assert_eq!(e.set_line_hints(hints("1 usage", "2 usages")), [row]);
        // The unseen one is there once scrolled to, on the same row.
        assert_eq!(e.line_hints[1].1[0].text, "2 usages");
        assert_eq!(e.folded().hint_at(151).map(|h| h.0), Some(150));
        // An edit moved the hints' lines since: rows move again.
        e.buffer.set_caret(0, false);
        e.buffer.insert("\n");
        assert_eq!(e.set_line_hints(hints("1 usage", "2 usages")), [e.bounds]);
    }

    /// With a scroll sink (D-300), up and down scrolling goes to it, not
    /// the view; without a track there's no room kept for one.
    #[test]
    fn scrolling_can_go_elsewhere() {
        let text: String = (0..300).map(|i| format!("{i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let sink: std::rc::Rc<std::cell::Cell<f32>> = Default::default();
        let e = tree.get_mut::<EditorView>(id).unwrap();
        e.set_scroll_sink(Some(sink.clone()));
        let wide = e.text_viewport_width();
        e.set_track(false);
        assert!(
            e.text_viewport_width() > wide,
            "the track's room is the text's"
        );
        tree.scroll((100.0, 100.0), 0.0, 60.0, true);
        assert_eq!(sink.get(), 60.0);
        assert_eq!(
            tree.get_mut::<EditorView>(id).unwrap().scroll_y,
            0.0,
            "it stayed"
        );
        tree.get_mut::<EditorView>(id)
            .unwrap()
            .set_scroll_sink(None);
        tree.scroll((100.0, 100.0), 0.0, 60.0, true);
        assert!(tree.get_mut::<EditorView>(id).unwrap().scroll_y > 0.0);
    }

    /// `restyle_if_changed` (D-299) asks the styles for rows only when
    /// their generation or the text moved, not for a scroll.
    #[test]
    fn restyling_waits_for_new_styles() {
        use std::cell::Cell;
        use std::rc::Rc;
        struct Counted(Rc<Cell<usize>>, Rc<Cell<u64>>);
        impl LineStyles for Counted {
            fn line_styles(
                &self,
                _: &ropey::Rope,
                rows: Range<usize>,
            ) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
                self.0.set(self.0.get() + 1);
                vec![Vec::new(); rows.len()]
            }
            fn generation(&self) -> u64 {
                self.1.get()
            }
        }
        let text: String = (0..200).map(|i| format!("{i}\n")).collect();
        let mut e = editor(&text);
        let (calls, generation) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        e.set_line_styles(Rc::new(Counted(calls.clone(), generation.clone())));
        e.restyle_if_changed();
        assert_eq!(calls.get(), 1, "first time");
        e.restyle_if_changed();
        e.set_scroll_y(400.0);
        e.restyle_if_changed();
        assert_eq!(calls.get(), 1, "nothing new, scrolling included");
        generation.set(1);
        e.restyle_if_changed();
        assert_eq!(calls.get(), 2, "a new parse");
        e.buffer.insert("x");
        e.restyle_if_changed();
        assert_eq!(calls.get(), 3, "an edit");
    }

    /// A labelled fold (a diff's unchanged lines, D-297) is one row, its
    /// label instead of its first line; a click anywhere on it opens it.
    /// Line labels replace the numbers and size the gutter; stripe marks
    /// report the track to repaint only when they change.
    #[test]
    fn labelled_folds_line_labels_and_stripe_marks() {
        let text: String = (0..20).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        let rows = e.row_count();
        e.collapse_labeled(2, 9, "8 unchanged lines".into());
        assert_eq!(e.row_count(), rows - 7, "eight lines, one row");
        assert_eq!(e.fold_label(2), Some("8 unchanged lines"));
        assert_eq!((e.row_of(2), e.row_of(10), e.line_of_row(3)), (2, 3, 10));
        // A click far along the row, past any text: opened.
        let b = e.bounds;
        let y = b.y + 2.0 * e.line_h + e.line_h / 2.0;
        tree.mouse_down((b.x + b.w * 0.6, y), winit::event::MouseButton::Left, 1);
        tree.mouse_up((b.x + b.w * 0.6, y), winit::event::MouseButton::Left);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), rows, "opened");
        assert_eq!(e.fold_label(2), None);
        let narrow = e.gutter_width();
        e.set_line_labels(Some(std::rc::Rc::new(vec!["12 130".to_string(); 21])));
        assert_eq!(e.number_text(0), "12 130");
        assert!(e.gutter_width() > narrow, "room for the labels");
        assert!(
            e.set_stripe_marks(vec![(1..3, Paint::Fixed(Color::hex(0x447152)))])
                .is_some()
        );
        assert!(
            e.set_stripe_marks(vec![(1..3, Paint::Fixed(Color::hex(0x447152)))])
                .is_none(),
            "unchanged"
        );
    }

    /// A line may have several gutter icons, side by side (D-493): the
    /// column widens for the line with the most, each icon is clicked and
    /// explained on its own, and a line with one keeps the first slot.
    /// A variable's lifetime (S23): its column repainted over its lines
    /// only, and its tip over the bar.
    #[test]
    fn a_variable_lifetime_in_the_gutter() {
        let (mut tree, id) = in_tree("a\nb\nc\nd\ne\n");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        let l = Lifetime {
            used: 1..=2,
            held_to: 3,
            tip: "`x` (estimated)".into(),
        };
        let rects = e.set_lifetime(Some(l.clone()));
        assert_eq!(rects.len(), 1);
        let r = rects[0];
        assert!(r.w < 10.0, "a narrow column");
        assert!((r.h - 3.0 * e.line_h).abs() < 0.01, "lines 1 to 3");
        assert!(e.set_lifetime(Some(l)).is_empty(), "the same: nothing");
        let x = e.coverage_x() + 1.0;
        let (top, lh) = (e.bounds.y, e.line_h);
        let y = |line: usize| top + line as f32 * lh + lh / 2.0;
        assert_eq!(e.tooltip((x, y(2))).as_deref(), Some("`x` (estimated)"));
        assert_eq!(e.tooltip((x, y(0))), None, "before it's declared");
        assert_eq!(e.set_lifetime(None).len(), 1, "cleared: its lines again");
        assert_eq!(e.tooltip((x, y(2))), None);
    }

    #[test]
    fn several_gutter_icons_on_a_line() {
        let (mut tree, id) = in_tree("a\nb\nc\n");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let icon = || oxide_ui::icons::gutter_run().clone();
        let e = tree.get_mut::<EditorView>(id).unwrap();
        let narrow = e.gutter_width();
        let one = e.set_gutter_markers(vec![(1, icon())]);
        assert!(one.iter().all(|r| r.h < e.bounds.h), "one row repainted");
        assert_eq!(e.gutter_width(), narrow, "one icon a line fits");
        let first = e.marker_rect(1);
        let all = e.set_gutter_markers(vec![(1, icon()), (1, icon()), (2, icon())]);
        assert_eq!(all, vec![e.bounds], "the column widened: everything moved");
        assert_eq!(e.gutter_width(), narrow + ICON_STEP);
        let (a, b) = (e.marker_rect_at(1, 0), e.marker_rect_at(1, 1));
        assert_eq!(b.x, a.x + ICON_STEP);
        assert_eq!(
            a.x, first.x,
            "numbers and the first icon stay; the text moves"
        );
        e.set_gutter_marker_tips(vec![((1, 1), "Overridden".into())]);
        let mid = (b.x + b.w / 2.0, b.y + b.h / 2.0);
        assert_eq!(e.tooltip(mid).as_deref(), Some("Overridden"));
        assert_eq!(
            e.tooltip((a.x + 2.0, a.y + 2.0)),
            None,
            "the first has none"
        );
        tree.mouse_down(mid, winit::event::MouseButton::Left, 1);
        tree.mouse_up(mid, winit::event::MouseButton::Left);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        assert_eq!(e.take_marker_clicks(), vec![(1, 1)]);
        e.set_gutter_markers(vec![(1, icon())]);
        assert_eq!(e.gutter_width(), narrow, "narrow again");
    }

    /// Over a line number its breakpoint's dot fades in (D-242), and out
    /// once the mouse moves on; the numbers' column has no separate
    /// breakpoint column any more.
    #[test]
    fn a_breakpoint_dot_fades_in_over_a_number() {
        let (mut tree, id) = in_tree("a\nb\nc\n");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let (cell, digits) = {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            (e.number_rect(1), 3.0 * e.char_w)
        };
        {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            assert_eq!(
                e.gutter_width(),
                digits + 4.0 + e.number_right() + e.annotation_w + e.fold_w(),
                "no breakpoint column"
            );
        }
        let fade = |tree: &mut oxide_ui::kit::WidgetTree| {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            e.dot_fades.iter().find(|f| f.0 == 1).map_or(0.0, |f| f.1)
        };
        tree.mouse_moved((cell.x + cell.w - 4.0, cell.y + cell.h / 2.0));
        tree.update(DOT_FADE / 2.0);
        assert!((fade(&mut tree) - 0.5).abs() < 1e-3, "half-way");
        assert!(
            (DOT_FADE - 0.09).abs() < 1e-6,
            "0.75 of the markers' 0.12 s"
        );
        while tree.update(1.0 / 120.0) {}
        assert_eq!(fade(&mut tree), 1.0);
        // Into the text: it fades out, and the fold markers' hover too.
        tree.mouse_moved((600.0, cell.y + cell.h / 2.0));
        while tree.update(1.0 / 120.0) {}
        assert_eq!(fade(&mut tree), 0.0);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.dot_fades.is_empty(), "forgotten once gone");
    }

    /// Blame's column (D-475): it slides open, its labels riding in with
    /// its edge and fading as it goes (D-484), and closes the same way
    /// back, the labels kept until it has. Its labels are the line
    /// numbers' size, in the text's colour.
    #[test]
    fn the_blame_column_slides_open_and_closed() {
        let (mut tree, id) = in_tree("a\nb\nc\n");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let state = |tree: &mut oxide_ui::kit::WidgetTree| {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            (
                e.annotation_w,
                e.annotation_full,
                e.annotation_alpha(),
                e.annotations.is_some(),
            )
        };
        let labels = vec![
            Some("Sam  2d".to_string()),
            None,
            Some("Ann  3w".to_string()),
        ];
        {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            assert!(e.set_annotations(Some(labels.clone())));
            assert!(e.annotations_shown());
            assert!(!e.set_annotations(Some(labels.clone())), "the same again");
        }
        tree.start_animation(id);
        let (w, full, alpha, _) = state(&mut tree);
        assert_eq!((w, alpha), (0.0, 0.0), "closed at first");
        // Measured in the numbers' size: narrower than in the text's.
        let char_w = tree.get_mut_quiet::<EditorView>(id).unwrap().char_w;
        assert!(full < 9.0 * char_w + 16.0, "{full}");
        tree.update(BLAME_SLIDE * 0.3);
        let (w, _, alpha, _) = state(&mut tree);
        assert!(w > 0.0 && w < full, "sliding: {w}");
        // Easing out: most of the way open a third of the way in (D-487).
        assert!(w > 0.7 * full, "fast, then settling: {w} of {full}");
        // The text fades with the slide, on its curve, and rides in with
        // the column's edge (D-484).
        assert!(
            (alpha - w / full).abs() < 0.02,
            "in concert: {alpha} vs {}",
            w / full
        );
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.annotation_text_x(), e.bounds.x + 8.0 - (full - w));
        while tree.update(1.0 / 120.0) {}
        let (w, _, alpha, _) = state(&mut tree);
        assert_eq!((w, alpha), (full, 1.0));
        // Closing: the text goes first, the labels stay until it's shut.
        assert!(
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .set_annotations(None)
        );
        tree.start_animation(id);
        tree.update(BLAME_SLIDE * 0.3);
        let (w, _, alpha, kept) = state(&mut tree);
        assert!(w > 0.0 && alpha < 1.0 && kept, "{w} {alpha}");
        // Closing eases out too (D-487): most of the way shut a third of
        // the way in, settling gently into its edge, not the opening's
        // curve backwards (an ease-in that slammed shut).
        assert!(w < 0.3 * full, "fast, then settling: {w} of {full}");
        // Reversed midway: on from where it is, no jump.
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_annotations(Some(labels.clone()));
        assert_eq!(e.annotation_w, w, "no jump when it turns round");
        tree.start_animation(id);
        while tree.update(1.0 / 120.0) {}
        assert_eq!(state(&mut tree).0, full, "open again");
        tree.get_mut_quiet::<EditorView>(id)
            .unwrap()
            .set_annotations(None);
        tree.start_animation(id);
        while tree.update(1.0 / 120.0) {}
        assert_eq!(state(&mut tree), (0.0, 0.0, 0.0, false));
        // Instant motion (the verifiers'): at once.
        theme::motion::set_instant(true);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_annotations(Some(labels));
        let open = (e.annotation_w, e.annotation_alpha());
        e.set_annotations(None);
        let shut = e.annotations.is_none();
        theme::motion::set_instant(false);
        assert_eq!(open, (full, 1.0));
        assert!(shut);
    }

    /// Blame's interactions (D-662): the mouse on an annotation hovers its
    /// line (and lights its commit's lines), leaving the column ends it; a
    /// right-click asks for the menu; a line without a label is neither.
    #[test]
    fn annotations_hover_and_ask_for_menus() {
        use winit::event::MouseButton;
        let (mut tree, id) = in_tree("a\nb\nc\n");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        theme::motion::set_instant(true);
        {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            e.set_annotations(Some(vec![Some("x".into()), None, Some("y".into())]));
            assert!(e.set_annotation_shading(
                vec![Some(0), None, Some(0)],
                vec![Some(0.0), None, Some(0.0)]
            ));
            assert!(!e.set_annotation_shading(
                vec![Some(0), None, Some(0)],
                vec![Some(0.0), None, Some(0.0)]
            ));
        }
        theme::motion::set_instant(false);
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let (r0, r1) = {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            (e.annotation_rect(0), e.annotation_rect(1))
        };
        let mid = |r: Rect| (r.x + 2.0, r.y + r.h / 2.0);
        tree.mouse_moved(mid(r0));
        let hovered = |tree: &mut oxide_ui::kit::WidgetTree| {
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .annotation_hovered(Duration::ZERO)
        };
        assert_eq!(hovered(&mut tree), Some(0));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.annotation_hovered(Duration::from_secs(60)),
            None,
            "not rested yet"
        );
        tree.mouse_moved(mid(r1));
        assert_eq!(hovered(&mut tree), None, "no label there");
        tree.mouse_moved((600.0, r0.y + 2.0));
        assert_eq!(hovered(&mut tree), None);
        tree.mouse_down(mid(r0), MouseButton::Right, 1);
        tree.mouse_up(mid(r0), MouseButton::Right);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.take_annotation_menus()
                .iter()
                .map(|m| m.0)
                .collect::<Vec<_>>(),
            [0]
        );
        assert!(
            e.take_annotation_clicks().is_empty(),
            "a right-click isn't a click"
        );
    }

    /// A selection's corners (D-245): rounded where its outline turns
    /// outwards, square where a row above or below carries it on.
    #[test]
    fn selection_corners_round_where_the_outline_turns_outwards() {
        // Alone: all four.
        assert_eq!(selection_corners((10.0, 50.0), None, None), [true; 4]);
        // A first row from mid-line over a full one: its bottom left sits
        // on the row below, its bottom right sticks out.
        assert_eq!(
            selection_corners((30.0, 80.0), None, Some((0.0, 60.0))),
            [true, true, false, true]
        );
        // Rows the same at the left: square there, both ways.
        assert_eq!(
            selection_corners((0.0, 40.0), Some((0.0, 80.0)), Some((0.0, 20.0))),
            [false, false, false, true]
        );
        // A row ending where the one above starts doesn't join it.
        assert_eq!(
            selection_corners((0.0, 30.0), Some((30.0, 80.0)), None),
            [true, true, true, true]
        );
        // Equal ends (to half a pixel): square.
        assert_eq!(
            selection_corners((0.0, 40.0), Some((0.0, 40.2)), None),
            [false, false, true, true]
        );
    }

    /// Inward corners' fillets (D-246): a short row between longer ones
    /// gets one each side of its end, against the rows above and below; a
    /// row starting right of the one above gets one before its start; the
    /// radius no wider than the neighbour runs on.
    #[test]
    fn selection_fillets_round_the_inward_corners() {
        let r = Rect::new(0.0, 20.0, 16.0, 20.0);
        let f = selection_fillets(r, Some((0.0, 100.0)), Some((0.0, 100.0)));
        assert_eq!(
            f,
            vec![
                (Rect::new(16.0, 20.0, 3.0, 3.0), (19.0, 23.0), 3.0),
                (Rect::new(16.0, 37.0, 3.0, 3.0), (19.0, 37.0), 3.0),
            ]
        );
        // The row above starts further left and ends just past: narrower.
        let r = Rect::new(40.0, 20.0, 20.0, 20.0);
        let f = selection_fillets(r, Some((0.0, 62.0)), None);
        assert_eq!(
            f,
            vec![
                (Rect::new(60.0, 20.0, 2.0, 2.0), (62.0, 22.0), 2.0),
                (Rect::new(37.0, 20.0, 3.0, 3.0), (37.0, 23.0), 3.0),
            ]
        );
        // Flush, or not touching: none.
        assert!(selection_fillets(r, Some((40.0, 60.0)), Some((60.0, 90.0))).is_empty());
    }

    /// The rest of S1's editing keys through the editor (D-587): ⇧⏎
    /// starts a new line in code but stays a newline in a plain text box;
    /// ⌥⌘⏎, ⇧⌘⏎, ⌃M, ⌥⌘[ / ⌥⌘], ⌥⇧⌘← / → and Next / Previous Change.
    #[test]
    fn s1_editing_and_navigation_keys() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("fn a() {\n    f(x, y)\n}\n");
        fn e(tree: &mut oxide_ui::kit::WidgetTree, id: oxide_ui::kit::WidgetId) -> &mut EditorView {
            tree.get_mut_quiet::<EditorView>(id).unwrap()
        }
        fn line_col(
            tree: &mut oxide_ui::kit::WidgetTree,
            id: oxide_ui::kit::WidgetId,
        ) -> (usize, usize) {
            let b = &e(tree, id).buffer;
            b.char_to_line_col(b.caret())
        }
        e(&mut tree, id).buffer.set_pairs(oxide_text::Pairs::code());
        e(&mut tree, id)
            .buffer
            .set_statements(oxide_text::Statements {
                end: Some(';'),
                blocks: Vec::new(),
            });
        e(&mut tree, id).buffer.set_caret(15, false); // in `x`
        tree.perform_action(&MOVE_ELEMENT_RIGHT);
        assert_eq!(e(&mut tree, id).buffer.line(1), "    f(y, x)");
        tree.perform_action(&COMPLETE_STATEMENT);
        assert_eq!(e(&mut tree, id).buffer.line(1), "    f(y, x);");
        tree.perform_action(&START_NEW_LINE_BEFORE);
        assert_eq!(e(&mut tree, id).buffer.line(1), "    ");
        tree.perform_action(&START_NEW_LINE);
        assert_eq!(e(&mut tree, id).buffer.line_count(), 6);
        // ⌃M from the `{` to its `}`; ⌥⌘[ back to the `{`.
        e(&mut tree, id).buffer.set_caret(7, false);
        tree.perform_action(&MATCH_BRACE);
        let end = e(&mut tree, id).buffer.caret();
        assert_eq!(e(&mut tree, id).buffer.rope().char(end), '}');
        e(&mut tree, id).buffer.set_caret(end, false);
        tree.perform_action(&CODE_BLOCK_START);
        assert_eq!(e(&mut tree, id).buffer.caret(), 7);
        e(&mut tree, id).buffer.set_caret(10, false);
        tree.perform_action(&CODE_BLOCK_END);
        assert_eq!(e(&mut tree, id).buffer.caret(), end + 1);
        // Next / Previous Change: by the change markers, round the end.
        assert!(tree.perform_action(&NEXT_CHANGE).is_none(), "none to go to");
        e(&mut tree, id).set_change_markers(vec![
            ChangeMarker {
                lines: 1..2,
                kind: ChangeKind::Added,
                staged: false,
                whitespace: false,
            },
            ChangeMarker {
                lines: 4..4,
                kind: ChangeKind::Deleted,
                staged: false,
                whitespace: false,
            },
        ]);
        e(&mut tree, id).buffer.set_caret(0, false);
        tree.perform_action(&NEXT_CHANGE);
        assert_eq!(line_col(&mut tree, id), (1, 0));
        tree.perform_action(&NEXT_CHANGE);
        assert_eq!(line_col(&mut tree, id).0, 4);
        tree.perform_action(&NEXT_CHANGE);
        assert_eq!(line_col(&mut tree, id).0, 1);
        tree.perform_action(&PREVIOUS_CHANGE);
        assert_eq!(line_col(&mut tree, id).0, 4);

        // A plain text box: ⇧⏎ isn't Start New Line, so it's a newline.
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let id = tree.add(EditorView::new("ab", None, Box::new(|_| Vec::new())).plain("message"));
        tree.set_root(id);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.set_focus(Some(id));
        assert!(tree.perform_action(&START_NEW_LINE).is_none());
    }

    /// Copies are remembered for Paste from History (D-587), newest first
    /// without repeats; a line copied whole pastes above the caret's line.
    #[test]
    fn copies_are_remembered_and_lines_paste_above() {
        remember_copied("first", false);
        remember_copied("second\n", true);
        remember_copied("first", false);
        let h = clipboard_history();
        assert_eq!(&h[..2], ["first", "second\n"]);
        let (mut tree, id) = in_tree("one\ntwo");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_pairs(oxide_text::Pairs::code());
        e.buffer.set_caret(5, false);
        remember_copied("zero\n", true);
        e.paste_text("zero\n");
        assert_eq!(e.buffer.text(), "one\nzero\ntwo");
        // Not the whole-line copy: at the caret.
        remember_copied("X", false);
        e.paste_text("X");
        assert_eq!(e.buffer.text(), "one\nzero\ntXwo");
    }

    /// What the editor shows (D-589): without line numbers the gutter is
    /// only its icons' and folds' width; the typeface and visuals report
    /// a change once; ⌘-wheel and pinch change the shared zoom only where
    /// gestures are on.
    /// Pasted code is kept as the lines it landed on, following later
    /// edits, until taken (D-601).
    #[test]
    fn pasted_lines_are_kept_until_taken() {
        let (mut tree, id) = in_tree("fn a() {\n    \n}\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_caret(13, false);
        assert!(!e.has_pasted());
        e.paste_text("let s = HashSet::new();\nlet t = 1;");
        assert!(e.has_pasted());
        e.buffer.set_caret(0, false);
        e.buffer.insert("// x\n");
        let r = e.take_pasted();
        assert_eq!(r.len(), 1);
        let text = e.buffer.rope().slice(r[0].clone()).to_string();
        assert!(
            text.contains("HashSet::new()") && text.contains("let t = 1;"),
            "{text:?}"
        );
        assert!(e.take_pasted().is_empty() && !e.has_pasted());
    }

    /// The caret line's problem shows after it (D-598): an error before a
    /// warning, nothing on other lines, with several carets or with the
    /// setting off; moving to the line repaints it.
    #[test]
    fn inline_problem_follows_the_caret() {
        let (mut tree, id) = in_tree("let a = 1;\nlet b = 2;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let d = |line: usize, error: bool, message: &str| EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line,
            start: 4,
            end: 5,
            message: message.into(),
            error,
        };
        e.set_diagnostics(vec![
            d(1, false, "unused variable: `b`"),
            d(1, true, "mismatched types\nexpected `u8`"),
        ]);
        e.buffer.set_caret(0, false);
        assert!(e.inline_problem(0).is_none() && e.inline_problem(1).is_none());
        e.buffer.set_caret(12, false);
        assert_eq!(
            e.inline_problem(1).map(|d| d.message.as_str()),
            Some("mismatched types\nexpected `u8`")
        );
        e.buffer.add_carets([1]);
        assert!(e.inline_problem(1).is_none(), "not with several carets");
        e.buffer.clear_extra_carets();
        e.buffer.set_caret(12, false);
        assert!(e.inline_problem(1).is_some());
        let v = Visuals {
            after_caret_line: AfterCaretLine::Nothing,
            ..Visuals::default()
        };
        e.set_visuals(v);
        assert!(e.inline_problem(1).is_none(), "off");
    }

    /// The caret line's blame (D-1152): drawn instead of its problem when
    /// the visuals say so, only on the line it's for while the caret is
    /// there with no other carets; setting it repaints the rows.
    #[test]
    fn inline_blame_follows_the_caret() {
        let (mut tree, id) = in_tree("let a = 1;\nlet b = 2;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_diagnostics(vec![EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line: 1,
            start: 4,
            end: 5,
            message: "unused variable: `b`".into(),
            error: false,
        }]);
        e.buffer.set_caret(12, false);
        let rows = e.set_caret_blame(Some((1, "Ann Lee, 2 years ago • Initial commit".into())));
        assert_eq!(rows.len(), 1, "its row repainted");
        assert!(
            e.set_caret_blame(Some((1, "Ann Lee, 2 years ago • Initial commit".into())))
                .is_empty()
        );
        assert!(e.inline_blame(1).is_none(), "the problem by default");
        assert!(e.inline_problem(1).is_some());
        e.set_visuals(Visuals {
            after_caret_line: AfterCaretLine::Blame,
            ..Visuals::default()
        });
        assert!(e.inline_problem(1).is_none(), "one or the other");
        assert_eq!(
            e.after_caret_text(1).map(|(t, _, blame)| (t, blame)),
            Some(("Ann Lee, 2 years ago • Initial commit", true))
        );
        e.buffer.set_caret(0, false);
        assert!(
            e.inline_blame(0).is_none() && e.inline_blame(1).is_none(),
            "another line"
        );
        e.buffer.set_caret(12, false);
        e.buffer.add_carets([1]);
        assert!(e.inline_blame(1).is_none(), "not with several carets");
        e.buffer.clear_extra_carets();
        e.buffer.set_caret(12, false);
        assert!(e.inline_blame(1).is_some());
        assert!(
            e.inline_blame_hovered(Duration::ZERO).is_none(),
            "not hovered"
        );
    }

    #[test]
    fn visuals_typeface_and_zoom_gestures() {
        let (mut tree, id) = in_tree("fn a() {}\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let with_numbers = e.gutter_width();
        let mut v = Visuals {
            line_numbers: false,
            whitespace: true,
            right_margin: Some(80),
            zoom_gestures: false,
            after_caret_line: AfterCaretLine::Problem,
            special_chars: true,
            fold_arrows: FoldArrows::Hover,
            scrollbar_lens: true,
        };
        assert!(e.set_visuals(v.clone()));
        assert!(!e.set_visuals(v.clone()), "once");
        assert!(e.gutter_width() < with_numbers - 2.0 * e.char_w);
        assert!(e.set_typeface("Menlo, JetBrains Mono", false));
        assert!(!e.set_typeface("Menlo, JetBrains Mono", false));
        assert!(!e.style.ligatures);
        assert!(e.set_separators(vec![3, 0, 3]));
        assert_eq!(e.separators, [0, 3]);
        let zoom: std::rc::Rc<std::cell::Cell<f32>> = Default::default();
        e.set_font_zoom(zoom.clone());
        let mid = (400.0, 300.0);
        tree.set_modifiers(winit::keyboard::ModifiersState::SUPER);
        tree.scroll(mid, 0.0, -3.0, false);
        assert_eq!(zoom.get(), 0.0, "gestures off: a scroll");
        v.zoom_gestures = true;
        tree.get_mut_quiet::<EditorView>(id).unwrap().set_visuals(v);
        tree.scroll(mid, 0.0, -3.0, false);
        assert_eq!(zoom.get(), 1.0, "a notch up: a point bigger");
        tree.set_modifiers(winit::keyboard::ModifiersState::empty());
        tree.magnify(mid, 0.1);
        assert_eq!(zoom.get(), 3.0, "a pinch outwards");
        // Painting with every visual on doesn't fail.
        tree.paint(
            &mut oxide_render::Scene::new(1.0),
            &mut oxide_render::TextSystem::new(),
        );
    }

    /// The problems widget and the error stripe (D-590): the level cuts
    /// what shows (and what F2 visits) to errors, then none, then back;
    /// the counts go to the next problem; a stripe mark shows its message
    /// under the mouse and, clicked, puts the caret on its problem.
    #[test]
    fn problems_widget_levels_and_stripe_marks() {
        use oxide_ui::kit::actions::*;
        use winit::event::MouseButton;
        let text: String = (0..40).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let p = |line, error| EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line,
            start: 0,
            end: 4,
            message: if error {
                "an error".into()
            } else {
                "a warning".into()
            },
            error,
        };
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.problems_widget().is_none(), "no problems, no widget");
        e.set_diagnostics(vec![p(5, false), p(20, true)]);
        let w = e.problems_widget().expect("the widget");
        let at = |part: f32| (w.x + 4.0 + part, w.y + w.h / 2.0);
        // The level: a click asks the owner for its menu (S19), which
        // sets errors only.
        assert_eq!(e.problem_counts(), [1, 1, 0, 0]);
        let counts = e.counts_w();
        assert_eq!(counts, 2.0 * WIDGET_COUNT, "an error and a warning");
        tree.mouse_down(at(counts + 5.0), MouseButton::Left, 1);
        tree.mouse_up(at(counts + 5.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.take_level_menu().is_some() && e.take_level_menu().is_none());
        assert_eq!(e.problem_level(), ProblemLevel::All, "not cycled");
        e.set_problem_level(ProblemLevel::Errors);
        assert_eq!(e.diagnostics().len(), 1);
        tree.perform_action(&NEXT_ERROR);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.buffer.char_to_line_col(e.buffer.caret()).0,
            20,
            "F2: errors only"
        );
        // Off, then all again; the widget stays to switch back.
        e.set_problem_level(ProblemLevel::Off);
        assert!(e.diagnostics().is_empty() && e.problems_widget().is_some());
        e.set_problem_level(ProblemLevel::All);
        e.buffer.set_caret(0, false);
        // The counts: to the next problem.
        tree.mouse_down(at(10.0), MouseButton::Left, 1);
        tree.mouse_up(at(10.0), MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.char_to_line_col(e.buffer.caret()).0, 5);
        // A stripe mark: its message on hover, its problem on a click.
        let m = e.stripe_mark(20);
        let pos = (m.x + 5.0, m.y + 2.0);
        tree.mouse_moved(pos);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.stripe_hover, Some(1));
        assert!(e.stripe_tip.is_some());
        tree.mouse_down(pos, MouseButton::Left, 1);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.char_to_line_col(e.buffer.caret()).0, 20);
        assert_eq!(e.hover_now(), Some(1), "its message at the caret");
        tree.paint(
            &mut oxide_render::Scene::new(1.0),
            &mut oxide_render::TextSystem::new(),
        );
    }

    /// Custom folding regions (D-590): comments in a language's own line
    /// comment or a block comment, C#'s `#region`, NetBeans' editor-fold;
    /// nested; an unclosed one left out.
    #[test]
    fn custom_regions_are_found_in_comments() {
        let text = "// region Imports\nuse a;\n// region inner\nuse b;\n// endregion\n// endregion\n\
                    #region C#\nx\n#endregion\n<!-- <editor-fold desc=\"Old\"> -->\ny\n<!-- </editor-fold> -->\n\
                    // region never closed\n";
        let found = find_regions(text.lines().map(str::to_string), Some("//"));
        let r = |first, last, name: &str| Region {
            first,
            last,
            name: name.into(),
        };
        assert_eq!(
            found,
            [
                r(0, 5, "Imports"),
                r(2, 4, "inner"),
                r(6, 8, "C#"),
                r(9, 11, "Old")
            ]
        );
        // `regional` isn't a region.
        assert!(
            find_regions(
                ["// regional".into(), "// endregion".into()].into_iter(),
                Some("//")
            )
            .is_empty()
        );
    }

    /// Fold Selection (D-590): the selected lines fold under the first;
    /// a custom region folds like a block (Collapse at the caret).
    #[test]
    fn fold_selection_and_regions_fold() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("a\nb\nc\nd\n// region R\ne\n// endregion\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_comment_tokens(CommentTokens {
            line: Some("//".into()),
            block: None,
            line_wrap: None,
        });
        e.buffer.set_caret(0, false);
        e.buffer.set_caret(5, true); // a..c
        assert!(e.validate(&COLLAPSE_SELECTION));
        tree.perform_action(&COLLAPSE_SELECTION);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.collapsed_lines(), [(0, 2)]);
        assert_eq!(e.custom_regions()[0].name, "R");
        assert!(
            e.blocks_in(0..7).contains(&(4, 6)),
            "a region is a block to fold"
        );
    }

    /// Usage highlights (D-586): kept in order, the rows of the old and
    /// new ones repainted, nothing when they're the same.
    #[test]
    fn usage_highlights_repaint_their_rows() {
        let (mut tree, id) = in_tree("let a = 1;\nlet b = a;\n\na += b;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let rows = e.set_usages(vec![(26..27, true), (4..5, true), (19..20, false)]);
        assert_eq!(e.usages()[0], (4..5, true), "in order");
        assert_eq!(rows.len(), 3, "rows 0, 1 and 3");
        assert!(
            e.set_usages(vec![(4..5, true), (19..20, false), (26..27, true)])
                .is_empty()
        );
        let rows = e.set_usages(Vec::new());
        assert_eq!(rows.len(), 3, "the old rows");
    }

    /// F2 / ⇧F2 (D-584): the caret to the next or previous problem,
    /// round past the end, its message shown until the caret moves; with
    /// none, F2 isn't the editor's.
    #[test]
    fn f2_goes_to_the_next_and_previous_problem() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("let a = 1;\nlet bb = 2;\nlet c = 3;\n");
        assert!(
            tree.perform_action(&NEXT_ERROR).is_none(),
            "no problems: not the editor's"
        );
        let problem = |line, start, end, message: &str| EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line,
            start,
            end,
            message: message.into(),
            error: true,
        };
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        // Out of order, as servers send them.
        e.set_diagnostics(vec![
            problem(2, 4, 5, "c unused"),
            problem(1, 4, 6, "bb unused"),
        ]);
        let caret = |tree: &mut oxide_ui::kit::WidgetTree| {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            e.buffer.char_to_line_col(e.buffer.caret())
        };
        tree.perform_action(&NEXT_ERROR);
        assert_eq!(caret(&mut tree), (1, 4));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.hover_now()
                .map(|i| e.diagnostics[i].message.clone())
                .as_deref(),
            Some("bb unused")
        );
        tree.perform_action(&NEXT_ERROR);
        assert_eq!(caret(&mut tree), (2, 4));
        // Round past the end, and back.
        tree.perform_action(&NEXT_ERROR);
        assert_eq!(caret(&mut tree), (1, 4));
        tree.perform_action(&PREVIOUS_ERROR);
        assert_eq!(caret(&mut tree), (2, 4));
        // Moving on hides the message.
        tree.perform_action(&MOVE_RIGHT);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.hover_now(), None);
    }

    /// Typing pairs brackets and quotes (D-583), a character at a time
    /// through the editor's events; Enter between them opens a line.
    #[test]
    fn typing_pairs_brackets_in_the_editor() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("");
        tree.get_mut_quiet::<EditorView>(id)
            .unwrap()
            .buffer
            .set_pairs(oxide_text::Pairs::code());
        for c in ["f", "(", "{"] {
            tree.key_event(&Event::Ime(Ime::Commit(c.into())));
        }
        tree.perform_action(&INSERT_NEWLINE);
        tree.key_event(&Event::Ime(Ime::Commit("x".into())));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.text(), "f({\n    x\n})");
        // Longer text (a composition) goes in as it is.
        tree.key_event(&Event::Ime(Ime::Commit("((".into())));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.text(), "f({\n    x((\n})");
    }

    /// ⌘/ with a line comment that closes (S19, Markdown's): the lines
    /// selected wrapped (blank ones left), then unwrapped.
    #[test]
    fn wrapped_line_comments_toggle() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree(
            "  # Title

text
",
        );
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_comment_tokens(CommentTokens {
            line: None,
            block: Some(("<!--".into(), "-->".into())),
            line_wrap: Some(("[//]: # (".into(), ")".into())),
        });
        e.buffer.set_caret(0, false);
        e.buffer.set_caret(15, true);
        tree.perform_action(&COMMENT_LINE);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.buffer.text(),
            "  [//]: # (# Title)

[//]: # (text)
"
        );
        e.buffer.set_caret(0, false);
        e.buffer.set_caret(e.buffer.len_chars(), true);
        tree.perform_action(&COMMENT_LINE);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.buffer.text(),
            "  # Title

text
"
        );
    }

    /// The editor's part of the editing essentials (D-251): ⌘/ with the
    /// language's line token, or its block tokens around the line without
    /// one; a prepared selection and swap done when their actions come
    /// (and not without one); bookmarks moved by edits.
    #[test]
    fn editing_essentials_in_the_editor() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("    a = 1\nb = 2\n");
        fn e(tree: &mut oxide_ui::kit::WidgetTree, id: oxide_ui::kit::WidgetId) -> &mut EditorView {
            tree.get_mut_quiet::<EditorView>(id).unwrap()
        }
        e(&mut tree, id).set_comment_tokens(CommentTokens {
            line: Some("//".into()),
            block: Some(("/*".into(), "*/".into())),
            line_wrap: None,
        });
        tree.perform_action(&COMMENT_LINE);
        assert_eq!(e(&mut tree, id).buffer.text(), "    // a = 1\nb = 2\n");
        e(&mut tree, id).set_comment_tokens(CommentTokens {
            line: None,
            block: Some(("<!--".into(), "-->".into())),
            line_wrap: None,
        });
        tree.perform_action(&COMMENT_LINE);
        assert_eq!(
            e(&mut tree, id).buffer.text(),
            "    // a = 1\n<!--b = 2-->\n"
        );
        assert!(
            tree.perform_action(&EXTEND_SELECTION).is_none(),
            "nothing prepared"
        );
        e(&mut tree, id).prepare_selection(0..4);
        assert!(tree.perform_action(&EXTEND_SELECTION).is_some());
        assert_eq!(e(&mut tree, id).buffer.selected_range(), 0..4);
        e(&mut tree, id).prepare_swap(0..=0, 1..=1);
        tree.perform_action(&MOVE_STATEMENT_DOWN);
        assert_eq!(
            e(&mut tree, id).buffer.text(),
            "<!--b = 2-->\n    // a = 1\n"
        );
        let _ = e(&mut tree, id).set_bookmarks(vec![(1, None)]);
        e(&mut tree, id).buffer.set_caret(0, false);
        tree.perform_action(&INSERT_NEWLINE);
        assert_eq!(e(&mut tree, id).bookmarks(), [(2, None)]);
    }

    /// Bookmarks go with lines that move (D-251): Move Line down past the
    /// next line, and a statement swapped with a two-line one.
    #[test]
    fn marks_move_with_moved_lines() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("a\nb\nc1\nc2\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let _ = e.set_bookmarks(vec![(0, Some('1')), (3, None)]);
        tree.perform_action(&MOVE_LINE_DOWN);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.text(), "b\na\nc1\nc2\n");
        assert_eq!(
            e.bookmarks(),
            [(1, Some('1')), (3, None)],
            "the mnemonic goes along"
        );
        e.prepare_swap(1..=1, 2..=3);
        tree.perform_action(&MOVE_STATEMENT_DOWN);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.text(), "b\nc1\nc2\na\n");
        assert_eq!(
            e.bookmarks(),
            [(2, None), (3, Some('1'))],
            "a's to 3, c2's to 2"
        );
    }

    /// A right-click in the text (D-244): the caret moves there, unless
    /// it's inside the selection (which the menu then acts on); the owner
    /// gets where, once.
    #[test]
    fn a_right_click_asks_for_the_context_menu() {
        let (mut tree, id) = in_tree("hello world\nsecond line\n");
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let at = |tree: &mut oxide_ui::kit::WidgetTree, line: usize, col: usize| {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            let r = e.char_rect(e.buffer.line_col_to_char(line, col));
            (r.x + 1.0, r.y + r.h / 2.0)
        };
        let p = at(&mut tree, 1, 3);
        tree.mouse_down(p, winit::event::MouseButton::Right, 1);
        tree.mouse_up(p, winit::event::MouseButton::Right);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.char_to_line_col(e.buffer.caret()), (1, 3));
        assert_eq!(e.take_context_menu(), Some(p));
        assert_eq!(e.take_context_menu(), None, "once");
        // Inside a selection: it stays.
        e.buffer.set_caret(0, false);
        e.buffer.set_caret(5, true);
        let p = at(&mut tree, 0, 2);
        tree.mouse_down(p, winit::event::MouseButton::Right, 1);
        tree.mouse_up(p, winit::event::MouseButton::Right);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.selected_range(), 0..5);
        assert!(e.take_context_menu().is_some());
    }

    /// Every row red: styles standing in for a finished parse.
    struct Red;

    impl LineStyles for Red {
        fn line_styles(
            &self,
            _rope: &ropey::Rope,
            rows: Range<usize>,
        ) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
            rows.map(|_| {
                vec![(
                    0..1,
                    SpanStyle {
                        color: oxide_render::Color::hex(0xff0000),
                        ..SpanStyle::default()
                    },
                )]
            })
            .collect()
        }
    }

    /// New styles (a parse that finished after the rows were drawn with
    /// the interim colours) repaint every visible row (D-235): before, a
    /// preview stayed uncoloured until it scrolled.
    #[test]
    fn new_styles_repaint_the_rows_drawn_before_them() {
        let (mut tree, id) = in_tree("a\nb\nc\n");
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut oxide_render::TextSystem::new());
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_line_styles(std::rc::Rc::new(Red));
        assert_eq!(
            e.restyle().len(),
            4,
            "the three lines and the last, empty one"
        );
        assert!(e.restyle().is_empty(), "then only what changes");
    }

    /// Blocks from braces, standing in for a syntax tree.
    struct Braces;

    impl Braces {
        fn all(rope: &ropey::Rope) -> Vec<(usize, usize)> {
            let mut open = Vec::new();
            let mut out = Vec::new();
            for (l, line) in rope.lines().enumerate() {
                for c in line.chars() {
                    match c {
                        '{' => open.push(l),
                        '}' => {
                            if let Some(a) = open.pop()
                                && l > a
                            {
                                out.push((a, l));
                            }
                        }
                        _ => {}
                    }
                }
            }
            out.sort_unstable();
            out
        }
    }

    impl Scopes for Braces {
        fn scopes_at(&self, rope: &ropey::Rope, line: usize) -> Vec<(usize, usize)> {
            Self::all(rope)
                .into_iter()
                .filter(|&(a, b)| a <= line && line <= b)
                .collect()
        }

        fn blocks_in(&self, rope: &ropey::Rope, lines: Range<usize>) -> Vec<(usize, usize)> {
            Self::all(rope)
                .into_iter()
                .filter(|(a, _)| lines.contains(a))
                .collect()
        }

        fn doc_blocks_in(
            &self,
            rope: &ropey::Rope,
            lines: Range<usize>,
        ) -> Vec<(usize, usize, String)> {
            let doc = |l: usize| {
                (l < rope.len_lines())
                    .then(|| rope.line(l).to_string())
                    .and_then(|t| {
                        let t = t.trim_start().strip_prefix("///")?;
                        Some(t.strip_prefix(' ').unwrap_or(t).to_string())
                    })
            };
            let mut out = Vec::new();
            let mut l = lines.start;
            while l > 0 && doc(l).is_some() && doc(l - 1).is_some() {
                l -= 1;
            }
            while l < lines.end {
                let Some(_) = doc(l) else {
                    l += 1;
                    continue;
                };
                let first = l;
                let mut md = String::new();
                while let Some(t) = doc(l) {
                    md.push_str(&t);
                    l += 1;
                }
                out.push((first, l - 1, md));
            }
            out
        }
    }

    const DOCS: &str =
        "fn x() {}\n/// Adds **two** numbers.\n///\n/// Really.\nfn add() {\n    1;\n}\n";

    #[test]
    fn soft_wrap_shows_a_long_line_on_rows_and_moves_by_them() {
        use oxide_ui::kit::actions::*;
        let long = "word ".repeat(60); // 300 columns
        let (mut tree, id) = in_tree(&format!("{long}\nnext\n"));
        tree.perform_action(&TOGGLE_SOFT_WRAP);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.soft_wrap());
        let cols = e.wrap_cols();
        let rows = e.row_count();
        assert!(
            rows > 3 && rows >= 300 / cols + 2,
            "{rows} rows at {cols} columns"
        );
        // Down goes through the long line's rows before the next line.
        tree.perform_action(&MOVE_DOWN);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let (line, col) = e.buffer.char_to_line_col(e.buffer.caret());
        assert_eq!(line, 0, "still the long line");
        assert!(col >= cols / 2, "on its second row: column {col}");
        assert_eq!(e.wrap_sub(0, col), 1);
        let r = e.char_rect(e.buffer.caret());
        let first = e.char_rect(0);
        assert_eq!(r.y - first.y, e.line_h, "drawn a row down");
        for _ in 0..(rows - 3) {
            tree.perform_action(&MOVE_DOWN);
        }
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.buffer.char_to_line_col(e.buffer.caret()).0,
            1,
            "then `next`"
        );
        // Typing more onto the long line adds rows.
        let end = e.buffer.line_len(0);
        e.buffer.set_caret(end, false);
        let before = e.row_count();
        tree.perform_action(&MOVE_LEFT);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.insert(&"x".repeat(cols));
        tree.perform_action(&MOVE_RIGHT);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.row_count() > before, "rows added");
        // Off again: a row per line.
        tree.perform_action(&TOGGLE_SOFT_WRAP);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 3);
    }

    /// ⌘← and ⌘→ on a wrapped line go to its row's start and end, not
    /// the whole line's (D-354); on its first row, smart Home as before.
    #[test]
    fn line_start_and_end_keep_to_the_wrapped_row() {
        use oxide_ui::kit::actions::*;
        let long = "word ".repeat(60);
        let (mut tree, id) = in_tree(&format!("{long}\n"));
        tree.perform_action(&TOGGLE_SOFT_WRAP);
        tree.perform_action(&MOVE_DOWN);
        let col = |tree: &mut oxide_ui::kit::WidgetTree| {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            e.buffer.char_to_line_col(e.buffer.caret()).1
        };
        let mid = col(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.wrap_sub(0, mid), 1, "on the second row");
        tree.perform_action(&MOVE_TO_BEGINNING_OF_LINE);
        let start = col(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.wrap_sub(0, start), 1, "the row's start: {start}");
        assert!(start > 0 && start <= mid);
        tree.perform_action(&MOVE_TO_END_OF_LINE);
        let end = col(&mut tree);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.wrap_sub(0, end), 1, "the row's end: {end}");
        assert!(
            end > mid && end < e.buffer.line_len(0),
            "not the line's end"
        );
    }

    #[test]
    fn a_doc_comment_renders_in_place_and_carets_go_round_it() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree(DOCS);
        let e = tree.get_mut::<EditorView>(id).unwrap();
        e.set_scopes(std::rc::Rc::new(Braces));
        e.buffer.set_caret(e.buffer.line_col_to_char(2, 0), false);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        tree.perform_action(&TOGGLE_RENDERED_DOC);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let docs = e.rendered_docs();
        assert_eq!((docs[0].first, docs[0].last), (1, 3));
        let rows: Vec<&str> = docs[0].rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(rows, ["Adds two numbers.", "", "Really."]);
        assert_eq!(
            caret_line(&mut tree, id),
            4,
            "the caret left it, for its item"
        );
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 8, "three lines, three rendered rows");
        assert_eq!(e.folded().locate(2), (1, 1));
        // Up goes over it.
        tree.perform_action(&MOVE_UP);
        assert_eq!(caret_line(&mut tree, id), 0);
        tree.perform_action(&MOVE_DOWN);
        assert_eq!(caret_line(&mut tree, id), 4);
        // On its item's line, ⌃⌥Q shows it as text again.
        tree.perform_action(&TOGGLE_RENDERED_DOC);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.rendered_docs().is_empty());
        // All of them; a caret put inside one shows it as text.
        tree.perform_action(&TOGGLE_ALL_RENDERED_DOCS);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.rendered_docs().len(), 1);
        e.buffer.set_caret(e.buffer.line_col_to_char(3, 2), false);
        tree.perform_action(&CANCEL);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.rendered_docs().is_empty());
    }

    const FOLDING: &str =
        "fn a() {\n    one;\n    if x {\n        two;\n    }\n}\nfn b() {\n    three;\n}\nend\n";

    fn folding_tree() -> (oxide_ui::kit::WidgetTree, oxide_ui::kit::WidgetId) {
        let (mut tree, id) = in_tree(FOLDING);
        tree.get_mut::<EditorView>(id)
            .unwrap()
            .set_scopes(std::rc::Rc::new(Braces));
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        (tree, id)
    }

    fn caret_line(tree: &mut oxide_ui::kit::WidgetTree, id: oxide_ui::kit::WidgetId) -> usize {
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.char_to_line_col(e.buffer.caret()).0
    }

    /// S19: recursive and level folding; scrolling the caret to the
    /// centre and the caret to the page's top and bottom.
    #[test]
    fn levels_recursion_centre_and_page_edges() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = folding_tree();
        let folds = |tree: &mut oxide_ui::kit::WidgetTree| -> Vec<(usize, usize)> {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            e.collapsed().iter().map(|f| (f.1, f.2)).collect()
        };
        // Everything to level 1: the top-level functions open, the `if`
        // inside one shut.
        tree.perform_action(&EXPAND_ALL_TO_LEVEL[0]);
        assert_eq!(folds(&mut tree), [(2, 4)]);
        tree.perform_action(&EXPAND_ALL_TO_LEVEL[1]);
        assert!(folds(&mut tree).is_empty(), "level 2 opens it");
        // Collapse Recursively in `a`: it and the `if`; the caret to its
        // first line.
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_caret(e.buffer.line_col_to_char(1, 2), false);
        tree.perform_action(&COLLAPSE_RECURSIVELY);
        assert_eq!(folds(&mut tree), [(0, 5), (2, 4)]);
        assert_eq!(caret_line(&mut tree, id), 0);
        // Expand to Level 1 there: `a` open, the `if` still shut.
        tree.perform_action(&EXPAND_TO_LEVEL[0]);
        assert_eq!(folds(&mut tree), [(2, 4)]);
        // Expand Recursively: all of `a`.
        tree.perform_action(&EXPAND_RECURSIVELY);
        assert!(folds(&mut tree).is_empty());
        // A long text, 120 px lines apart: the caret's line to the middle.
        let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_caret(e.buffer.line_col_to_char(150, 3), false);
        tree.perform_action(&SCROLL_TO_CENTER);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let (h, lh) = (e.bounds.h, e.line_h);
        let want = 150.0 * lh - (h - lh) / 2.0;
        assert!((e.scroll_y - want).abs() <= 1.0, "{} vs {want}", e.scroll_y);
        tree.perform_action(&CARET_TO_PAGE_TOP);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let top = (e.scroll_y / lh).ceil() as usize;
        assert_eq!(caret_line(&mut tree, id), top);
        assert_eq!(
            {
                let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
                e.buffer.char_to_line_col(e.buffer.caret()).1
            },
            3,
            "the column kept"
        );
        tree.perform_action(&CARET_TO_PAGE_BOTTOM_SEL);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let bottom = ((e.scroll_y + h) / lh).floor() as usize - 1;
        assert_eq!(caret_line(&mut tree, id), bottom);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(!e.buffer.sel.is_empty(), "with selection");
    }

    #[test]
    fn collapse_the_block_at_the_caret_and_move_past_it() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = folding_tree();
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_caret(e.buffer.line_col_to_char(3, 4), false); // `two`
        tree.perform_action(&COLLAPSE_REGION);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.collapsed().iter().map(|f| (f.1, f.2)).collect::<Vec<_>>(),
            [(2, 4)]
        );
        assert_eq!(
            e.row_count(),
            9,
            "two lines hidden (of 11, with the empty last)"
        );
        assert_eq!(
            caret_line(&mut tree, id),
            2,
            "the caret left the hidden lines"
        );
        tree.perform_action(&MOVE_DOWN);
        assert_eq!(caret_line(&mut tree, id), 5, "down: over the fold");
        tree.perform_action(&MOVE_UP);
        assert_eq!(caret_line(&mut tree, id), 2);
        // Again: the block around it.
        tree.perform_action(&COLLAPSE_REGION);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 6, "fn a's lines 1-5 hidden");
        assert_eq!(e.line_of_row(1), 6);
        tree.perform_action(&MOVE_UP);
        tree.perform_action(&EXPAND_REGION);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 9, "fn a open, its inner block still folded");
    }

    /// Adding selections with the mouse (S23): ⌥⇧-drag, ⌥⇧-double-click,
    /// ⌥⇧⌘-drag, each keeping what was selected.
    #[test]
    fn mouse_adds_selections() {
        use oxide_ui::kit::WidgetTree;
        use winit::event::MouseButton;
        use winit::keyboard::ModifiersState as M;
        let (mut tree, id) = in_tree("alpha beta\ngamma delta\nepsilon\n");
        let mut scene = oxide_render::Scene::new(1.0);
        let mut ts = oxide_render::TextSystem::new();
        tree.paint(&mut scene, &mut ts);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_selections(&[Selection { anchor: 0, head: 5 }]);
        let at = |tree: &mut WidgetTree, c: usize| {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            let r = e.char_rect(c);
            (r.x + 1.0, r.y + r.h / 2.0)
        };
        let texts = |tree: &mut WidgetTree| -> Vec<String> {
            let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
            let mut v = e.buffer.selections();
            v.sort_by_key(|s| s.range().start);
            v.iter()
                .map(|s| e.buffer.rope().slice(s.range()).to_string())
                .collect()
        };
        // ⌥⇧-drag over "beta".
        tree.set_modifiers(M::ALT | M::SHIFT);
        let (a, b) = (at(&mut tree, 6), at(&mut tree, 10));
        tree.mouse_down(a, MouseButton::Left, 1);
        tree.mouse_moved(b);
        tree.mouse_up(b, MouseButton::Left);
        assert_eq!(texts(&mut tree), ["alpha", "beta"]);
        // ⌥⇧-double-click on "delta".
        let d = at(&mut tree, 18);
        tree.mouse_down(d, MouseButton::Left, 1);
        tree.mouse_up(d, MouseButton::Left);
        tree.mouse_down(d, MouseButton::Left, 2);
        tree.mouse_up(d, MouseButton::Left);
        assert_eq!(texts(&mut tree), ["alpha", "beta", "delta"]);
        // ⌥⇧⌘-drag: a block over "eps".
        tree.set_modifiers(M::ALT | M::SHIFT | M::SUPER);
        let (a, b) = (at(&mut tree, 23), at(&mut tree, 26));
        tree.mouse_down(a, MouseButton::Left, 1);
        tree.mouse_moved(b);
        tree.mouse_up(b, MouseButton::Left);
        tree.set_modifiers(M::empty());
        assert_eq!(texts(&mut tree), ["alpha", "beta", "delta", "eps"]);
    }

    /// Virtual space (S23): a click past a line's end puts the caret
    /// there, drawn at that column; → goes on past it.
    #[test]
    fn virtual_space_clicks_and_moves() {
        use oxide_ui::kit::actions::*;
        use winit::event::MouseButton;
        let (mut tree, id) = in_tree("short\nand a longer line\n");
        let mut scene = oxide_render::Scene::new(1.0);
        let mut ts = oxide_render::TextSystem::new();
        tree.paint(&mut scene, &mut ts);
        set_virtual_space(true);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let r = e.char_rect(0);
        let at = (r.x + 12.0 * e.char_w, r.y + r.h / 2.0);
        tree.mouse_down(at, MouseButton::Left, 1);
        tree.mouse_up(at, MouseButton::Left);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.caret(), 5);
        assert_eq!(e.buffer.virtual_col(), Some(12));
        tree.perform_action(&MOVE_RIGHT);
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .buffer
                .virtual_col(),
            Some(13)
        );
        tree.paint(&mut scene, &mut ts);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(
            (e.caret_rect.x - (r.x + 13.0 * e.char_w)).abs() < 1.0,
            "drawn at the column"
        );
        set_virtual_space(false);
    }

    /// The lens over the scrollbar (S23): over the bar, the lines there
    /// beside it; off the bar, or a scroll, and it's gone; off in the
    /// settings, none.
    #[test]
    fn the_scrollbar_lens_previews_the_lines_there() {
        let text: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let (mut tree, id) = in_tree(&text);
        let mut scene = oxide_render::Scene::new(1.0);
        let mut ts = oxide_render::TextSystem::new();
        tree.paint(&mut scene, &mut ts);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let track = e.track_rect();
        let mid = (track.x + track.w / 2.0, track.y + track.h / 2.0);
        tree.mouse_moved(mid);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let (line, r) = e.lens.expect("shown");
        assert!((95..=105).contains(&line), "{line}");
        assert!(r.x + r.w <= track.x, "left of the bar");
        assert!(e.fixed_rects().contains(&r), "kept out of blits");
        tree.paint(&mut scene, &mut ts);
        tree.scroll(mid, 0.0, 20.0, true);
        assert!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().lens.is_none(),
            "a scroll hides it"
        );
        tree.mouse_moved(mid);
        tree.mouse_moved((track.x - 200.0, mid.1));
        assert!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().lens.is_none(),
            "off the bar"
        );
        let e = tree.get_mut::<EditorView>(id).unwrap();
        e.set_visuals(Visuals {
            scrollbar_lens: false,
            ..Visuals::default()
        });
        tree.mouse_moved(mid);
        assert!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().lens.is_none(),
            "off"
        );
    }

    /// Code Folding's settings (S23): the arrows always, or no outline;
    /// an error inside a folded block repaints its chip.
    #[test]
    fn fold_arrows_and_error_folds() {
        let (mut tree, id) = folding_tree();
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let with_outline = e.gutter_width();
        assert_eq!(e.fold_shown, 0.0, "on hover: hidden");
        e.set_visuals(Visuals {
            fold_arrows: FoldArrows::Always,
            ..Visuals::default()
        });
        assert_eq!(e.fold_shown, 1.0, "always: shown");
        e.set_visuals(Visuals {
            fold_arrows: FoldArrows::Off,
            ..Visuals::default()
        });
        assert_eq!(e.gutter_width(), with_outline - FOLD_W, "no outline");
        e.set_visuals(Visuals::default());
        e.collapse(6, 8);
        let chip_row = e.row_rect(6);
        let rects = e.set_diagnostics(vec![EditorDiagnostic {
            line: 7,
            start: 0,
            end: 1,
            message: "broken".into(),
            error: true,
            runtime: false,
            look: Look::default(),
        }]);
        assert!(rects.contains(&chip_row), "the folded line's chip");
    }

    /// What's drawn after a collapsed fold's first line (the caret line's
    /// problem, debug values, related places' labels) starts past the
    /// fold's chip, not over it.
    #[test]
    fn after_a_folded_line_is_past_its_chip() {
        let (mut tree, id) = folding_tree();
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let text_end = e.char_rect(e.buffer.line_col_to_char(6, usize::MAX)).x;
        assert_eq!(e.line_end_x(6), text_end, "not folded: its text's end");
        e.collapse(6, 8);
        let end = e.line_end_x(6);
        assert!(
            end > text_end + 3.0 * e.char_w,
            "past the chip `{{...}}`: {end} vs {text_end}"
        );
    }

    /// The problems widget counts every severity it's given, IntelliJ's:
    /// weak warnings with grammar errors, typos, each only when there are
    /// some; with none (fewer shown than all), a check.
    #[test]
    fn problems_widget_counts_every_severity() {
        let (mut tree, id) = in_tree("one two\nthree\n");
        let p = |look, error| EditorDiagnostic {
            line: 0,
            start: 0,
            end: 3,
            message: "a problem".into(),
            error,
            runtime: false,
            look,
        };
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.set_diagnostics(vec![p(Look::Typo, false), p(Look::Typo, false)]);
        assert_eq!(e.problem_counts(), [0, 0, 0, 2], "typos alone show");
        assert!(e.problems_widget().is_some());
        assert_eq!(e.counts_w(), WIDGET_COUNT);
        e.set_diagnostics(vec![
            p(Look::Auto, true),
            p(Look::Weak, false),
            p(Look::Grammar, false),
            p(Look::Typo, false),
            p(Look::Typo, true),
        ]);
        assert_eq!(e.problem_counts(), [2, 0, 2, 1], "an error's an error");
        assert_eq!(e.counts_w(), 3.0 * WIDGET_COUNT);
        e.set_diagnostics(Vec::new());
        e.set_problem_level(ProblemLevel::Errors);
        assert_eq!(e.counts_w(), WIDGET_COUNT, "the check");
    }

    #[test]
    fn remembered_folds_apply_where_blocks_still_match() {
        let (mut tree, id) = folding_tree();
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        // fn b is (6, 8); (2, 5) is no block any more.
        e.restore_folds(vec![(6, 8), (2, 5)]);
        assert!(e.apply_pending_folds());
        assert_eq!(e.collapsed_lines(), [(6, 8)]);
        // Language server ranges add folds the tree doesn't have.
        e.set_fold_ranges(vec![(1, 4), (6, 8)]);
        assert_eq!(e.blocks_in(0..12), [(0, 5), (1, 4), (2, 4), (6, 8)]);
    }

    #[test]
    fn collapse_all_then_a_caret_inside_opens_its_fold() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = folding_tree();
        tree.perform_action(&MOVE_TO_END_OF_DOCUMENT);
        tree.perform_action(&COLLAPSE_ALL_REGIONS);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 4, "fn a, fn b, end and the last line");
        // Typing above a fold keeps it.
        e.buffer.set_caret(0, false);
        tree.perform_action(&INSERT_NEWLINE);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 5);
        // A caret put inside (a search, a go-to) opens the folds round it.
        let inside = e.buffer.line_col_to_char(4, 8);
        e.buffer.set_caret(inside, false);
        // (Any action: Escape, which leaves the caret where it is.)
        tree.perform_action(&CANCEL);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.row_count(),
            10,
            "fn a and its inner block opened; fn b's two lines stay hidden"
        );
        tree.perform_action(&EXPAND_ALL_REGIONS);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.row_count(), 12);
        assert!(
            !tree
                .get_mut_quiet::<EditorView>(id)
                .unwrap()
                .validate(&EXPAND_ALL_REGIONS)
        );
    }

    #[test]
    fn a_completion_goes_in_at_every_caret_with_the_same_prefix() {
        let (mut tree, id) = in_tree("let a = fo\nlet b = fo\nlet c = ba\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_caret(10, false);
        e.buffer.toggle_caret(21);
        e.buffer.toggle_caret(32);
        // The primary (newest) is on the last line: complete there.
        let at = e.buffer.caret();
        let caret_line = e.buffer.char_to_line_col(at).0;
        assert_eq!(caret_line, 2);
        e.buffer.set_caret(10, false);
        e.buffer.add_carets([21, 32]);
        e.apply_completion(8..10, "foo()", false, Vec::new());
        assert_eq!(
            e.buffer.text(),
            "let a = foo()\nlet b = foo()\nlet c = ba\n",
            "not where the prefix differs"
        );
        assert_eq!(e.buffer.selections().len(), 3, "every caret kept");
    }

    #[test]
    fn column_selection_mode_grows_a_block_with_shift_moves() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("abcd\nefgh\nijkl\n");
        tree.get_mut_quiet::<EditorView>(id)
            .unwrap()
            .buffer
            .set_caret(1, false);
        tree.perform_action(&COLUMN_MODE);
        tree.perform_action(&MOVE_DOWN_SEL);
        tree.perform_action(&MOVE_DOWN_SEL);
        tree.perform_action(&MOVE_RIGHT_SEL);
        tree.perform_action(&MOVE_RIGHT_SEL);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.copied_text(), "bc\nfg\njk");
        // A plain move moves every caret (the block ends); off again,
        // ⇧-moves select text.
        tree.perform_action(&MOVE_RIGHT);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.selections().len(), 3);
        tree.perform_action(&CANCEL);
        tree.perform_action(&COLUMN_MODE);
        tree.perform_action(&MOVE_DOWN_SEL);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(!e.buffer.has_extra_carets());
        assert_eq!(
            e.copied_text(),
            "l\n",
            "an ordinary selection, from the newest caret (on the last line)"
        );
    }

    #[test]
    fn several_carets_from_actions_copy_and_escape() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("let a = 1;\nlet b = a;\nlet c = a + a;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.buffer.set_caret(4, false); // in the first `a`
        for _ in 0..3 {
            assert!(tree.perform_action(&ADD_NEXT_OCCURRENCE).is_some());
        }
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.selections().len(), 3, "the word, then two more");
        assert_eq!(e.copied_text(), "a\na\na");
        e.buffer.insert("x");
        assert_eq!(e.buffer.text(), "let x = 1;\nlet b = x;\nlet c = x + a;\n");
        // Escape drops the other carets first, then nothing's left to do.
        assert!(tree.perform_action(&CANCEL).is_some());
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(!e.buffer.has_extra_carets());
        assert!(tree.perform_action(&CANCEL).is_none());
        // Carets on the selected lines' ends, then each line's text copied.
        tree.perform_action(&SELECT_ALL);
        tree.perform_action(&CARETS_TO_LINE_ENDS);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(
            e.buffer.selections().len(),
            3,
            "not the empty last line, where the selection ends"
        );
        assert_eq!(e.copied_text(), "let x = 1;\nlet b = x;\nlet c = x + a;\n");
    }

    #[test]
    fn completions_with_snippets_and_imports() {
        use oxide_ui::kit::Event;
        use oxide_ui::kit::actions::*;
        use winit::event::Ime;
        let (mut tree, id) = in_tree("fn main() {\n    let v = Vec::ne;\n}\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        // `ne` (chars 29..31) → `with_capacity(${1:n})$0`, plus an import.
        e.apply_completion(
            29..31,
            "with_capacity(${1:n})$0",
            true,
            vec![(0..0, "use std::vec::Vec;\n".into())],
        );
        assert_eq!(
            e.buffer.text(),
            "use std::vec::Vec;\nfn main() {\n    let v = Vec::with_capacity(n);\n}\n"
        );
        assert_eq!(e.buffer.selected_text(), "n", "the placeholder is selected");
        // Typing replaces the placeholder; the session goes on.
        tree.key_event(&Event::Ime(Ime::Commit("16".into())));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.buffer.text().contains("with_capacity(16);"));
        assert!(e.snippet.is_some());
        // Tab: to $0, after the `)`; the session ends.
        tree.perform_action(&INSERT_TAB);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let (line, col) = e.buffer.char_to_line_col(e.buffer.caret());
        assert_eq!((line, col), (2, 34));
        assert!(e.snippet.is_none());
        // One undo takes back the completion and the import together
        // (the typing first).
        tree.perform_action(&UNDO);
        tree.perform_action(&UNDO);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.text(), "fn main() {\n    let v = Vec::ne;\n}\n");
    }

    #[test]
    fn cmd_hover_underlines_only_confirmed_words() {
        let (mut tree, id) = in_tree("let value = other_name;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let x = |col: f32| e.text_x() + (col + 0.5) * e.char_w;
        let (x_value, x_other) = (x(5.0), x(13.0));
        let y = e.bounds.y + LINE_HEIGHT / 2.0;
        tree.set_modifiers(winit::keyboard::ModifiersState::SUPER);
        tree.mouse_moved((x_value, y));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let at = e.link_probe().expect("asks about `value`");
        assert!(e.link().is_none(), "not underlined until it resolves");
        // Moved on to another word before the answer: it's ignored.
        tree.mouse_moved((x_other, y));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(e.confirm_link(at).is_none());
        let at = e.link_probe().unwrap();
        assert!(e.confirm_link(at).is_some());
        assert_eq!(e.link(), Some((0, 12..22)));
        assert_eq!(e.link_probe(), None, "already confirmed");
        // ⌘ released: gone.
        tree.set_modifiers(winit::keyboard::ModifiersState::empty());
        tree.mouse_moved((x_other, y));
        assert!(
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .link()
                .is_none()
        );
    }

    #[test]
    fn resting_on_a_word_asks_for_docs_once() {
        let (mut tree, id) = in_tree("let value = other_name;\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        let x = |col: f32| e.text_x() + (col + 0.5) * e.char_w;
        let (x_value, x_space, x_other) = (x(5.0), x(9.5), x(13.0));
        let y = e.bounds.y + LINE_HEIGHT / 2.0;
        tree.mouse_moved((x_value, y));
        let now = Instant::now();
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.hover_request(now), None, "not yet");
        let later = now + HOVER_DELAY + std::time::Duration::from_millis(50);
        assert_eq!(e.hover_request(later), Some(4), "the word `value`");
        assert_eq!(e.hover_request(later), None, "once per rest");
        // Moving within the word keeps the rest; to another word restarts.
        tree.mouse_moved((x_value + 3.0, y));
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .hover_request(later),
            None
        );
        tree.mouse_moved((x_other, y));
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.hovered_word(), Some(12..22));
        let much_later = Instant::now() + HOVER_DELAY + std::time::Duration::from_millis(50);
        assert_eq!(e.hover_request(much_later), Some(12));
        // Off a word: nothing to ask.
        tree.mouse_moved((x_space, y));
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().hovered_word(),
            None
        );
    }

    /// A live template (D-627): a variable's occurrences are typed
    /// together, a field computed from another follows it until it's
    /// typed in, Tab and ⇧Tab go through the stops, the last Tab ends at
    /// `$END$`, and undo takes it all back in one step.
    #[test]
    fn live_template_fields_link_and_follow() {
        use oxide_ui::kit::actions::*;
        use snippet::{TemplateField, TemplateText};
        let (mut tree, id) = in_tree("pd\n");
        // `eprintln!("$COPY$ = {:?}", $EXPR$);$END$`, COPY computed from
        // EXPR, and `$X$ + $X$`.
        let text = "eprintln!(\" = {:?}\", ); + ".to_string();
        let copy: snippet::Compute =
            std::rc::Rc::new(|get: &dyn Fn(&str) -> Option<String>| get("EXPR"));
        let t = TemplateText {
            fields: vec![
                TemplateField {
                    name: "EXPR".into(),
                    ranges: std::iter::once(21..21).collect(),
                    stop: true,
                    complete: false,
                    choices: Vec::new(),
                    compute: None,
                },
                TemplateField {
                    name: "COPY".into(),
                    ranges: std::iter::once(11..11).collect(),
                    stop: true,
                    complete: false,
                    choices: Vec::new(),
                    compute: Some(copy),
                },
                TemplateField {
                    name: "X".into(),
                    ranges: vec![23..23, 26..26],
                    stop: true,
                    complete: true,
                    choices: Vec::new(),
                    compute: None,
                },
            ],
            end: 22,
            text,
        };
        let e = tree.get_mut::<EditorView>(id).unwrap();
        e.insert_template(0..2, t);
        assert!(e.in_template());
        let text = |t: &mut oxide_ui::kit::WidgetTree| {
            t.get_mut_quiet::<EditorView>(id).unwrap().buffer.text()
        };
        for c in ["a", "b"] {
            tree.key_event(&Event::Ime(Ime::Commit(c.into())));
        }
        assert_eq!(text(&mut tree), "eprintln!(\"ab = {:?}\", ab); + \n");
        // COPY: typed in, it no longer follows.
        tree.perform_action(&INSERT_TAB);
        tree.key_event(&Event::Ime(Ime::Commit("z".into())));
        tree.perform_action(&INSERT_BACKTAB);
        tree.key_event(&Event::Ime(Ime::Commit("c".into())));
        assert_eq!(text(&mut tree), "eprintln!(\"z = {:?}\", c); + \n");
        // X: both places; reaching it asked for completion.
        tree.perform_action(&INSERT_TAB);
        tree.perform_action(&INSERT_TAB);
        assert_eq!(
            tree.take_pending_actions(),
            vec![CODE_COMPLETION],
            "complete()"
        );
        tree.key_event(&Event::Ime(Ime::Commit("x".into())));
        assert_eq!(text(&mut tree), "eprintln!(\"z = {:?}\", c);x + x\n");
        // Enter goes on, to the end: the session is over.
        tree.perform_action(&INSERT_NEWLINE);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert!(!e.in_template());
        assert_eq!(e.buffer.caret(), 24, "before the `;`");
        // One undo step back to the abbreviation.
        while e.buffer.text() != "pd\n" && e.buffer.undo() {}
        assert_eq!(e.buffer.text(), "pd\n");
    }

    #[test]
    fn tab_stops_cycle_and_escape_ends() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("x\n");
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        e.apply_completion(0..1, "f(${1:a}, ${2:b})", true, Vec::new());
        assert_eq!(e.buffer.selected_text(), "a");
        tree.perform_action(&INSERT_TAB);
        let sel = |t: &mut oxide_ui::kit::WidgetTree| {
            t.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .buffer
                .selected_text()
        };
        assert_eq!(sel(&mut tree), "b");
        tree.perform_action(&INSERT_BACKTAB);
        assert_eq!(sel(&mut tree), "a");
        assert_eq!(tree.perform_action(&CANCEL), Some(id));
        assert!(
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .snippet
                .is_none()
        );
        // Without a session, Tab is Tab again (over the selected `a`: to
        // the next tab stop).
        tree.perform_action(&INSERT_TAB);
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().buffer.text(),
            "f(  , b)\n"
        );
    }

    #[test]
    fn editing_commands_arrive_as_actions() {
        use oxide_ui::kit::actions::*;
        let (mut tree, id) = in_tree("one\ntwo\nthree\n");
        let caret = |t: &mut oxide_ui::kit::WidgetTree| {
            let e = t.get_mut_quiet::<EditorView>(id).unwrap();
            e.buffer.char_to_line_col(e.buffer.caret())
        };
        assert_eq!(tree.perform_action(&MOVE_DOWN), Some(id));
        assert_eq!(caret(&mut tree), (1, 0));
        tree.perform_action(&MOVE_TO_END_OF_LINE_SEL);
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id)
                .unwrap()
                .buffer
                .selected_text(),
            "two"
        );
        // Escape clears the selection…
        assert_eq!(tree.perform_action(&CANCEL), Some(id));
        // …and with nothing to cancel it travels on (to the window).
        assert_eq!(tree.perform_action(&CANCEL), None);
        tree.perform_action(&DUPLICATE_LINE);
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().buffer.text(),
            "one\ntwo\ntwo\nthree\n"
        );
        assert!(tree.validate_action(&UNDO).is_some());
        tree.perform_action(&UNDO);
        assert_eq!(
            tree.get_mut_quiet::<EditorView>(id).unwrap().buffer.text(),
            "one\ntwo\nthree\n"
        );
    }

    #[test]
    fn completion_popup_takes_arrows_before_the_editor() {
        use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList};
        use oxide_ui::kit::{OverlayOptions, actions::*};
        let (mut tree, id) = in_tree("f12\nnext\n");
        let popup = tree.show_overlay(
            Popup::default(),
            Rect::new(10.0, 10.0, 2.0, 20.0),
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let items = (0..3)
            .map(|i| PopupItem {
                label: format!("f12_{i}"),
                ..Default::default()
            })
            .collect();
        let mut list = PopupList::new(items, 3);
        list.overlay = Some(popup);
        let list = tree.add_child(popup, list);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());

        assert_eq!(
            tree.perform_action(&MOVE_DOWN),
            Some(list),
            "the popup takes the arrow"
        );
        assert_eq!(tree.get_mut_quiet::<PopupList>(list).unwrap().selected, 1);
        let e = tree.get_mut_quiet::<EditorView>(id).unwrap();
        assert_eq!(e.buffer.caret(), 0, "the editor's caret didn't move");
        tree.perform_action(&CANCEL);
        assert!(tree.overlays().is_empty(), "Escape closes the popup");
        assert_eq!(
            tree.perform_action(&MOVE_DOWN),
            Some(id),
            "now the editor gets it"
        );
    }

    #[test]
    fn word_before_caret_and_replace() {
        let mut e = editor("let x = foo_ba(1);\n");
        e.buffer.set_caret(14, false); // after "foo_ba"
        assert_eq!(e.word_before_caret(), Some((8, "foo_ba".to_string())));
        e.replace_chars(8..14, "foo_bar");
        assert_eq!(e.buffer.line(0), "let x = foo_bar(1);");
        assert_eq!(e.buffer.caret(), 15);
        e.buffer.undo();
        assert_eq!(e.buffer.line(0), "let x = foo_ba(1);");
        e.buffer.set_caret(9, false); // "x = |" — no word? (after "x = f")
        assert_eq!(e.word_before_caret(), Some((8, "f".to_string())));
        e.buffer.set_caret(8, false);
        assert_eq!(e.word_before_caret(), None, "empty word");
    }

    #[test]
    fn diagnostics_changes_dirty_only_affected_rows() {
        let mut e = editor("a\nb\nc\nd\n");
        let d = |line| EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line,
            start: 0,
            end: 1,
            message: "x".into(),
            error: true,
        };
        let rects = e.set_diagnostics(vec![d(1), d(3)]);
        assert_eq!(
            rects.len(),
            5,
            "rows 1 and 3 plus their error-stripe marks, and the problems widget (D-590)"
        );
        let rects = e.set_diagnostics(vec![d(1), d(3)]);
        assert!(rects.is_empty(), "unchanged diagnostics repaint nothing");
        let rects = e.set_diagnostics(vec![d(1)]);
        assert_eq!(
            rects.len(),
            4,
            "row 3 and its stripe mark, and the widget's counts"
        );
        assert_eq!(rects[0], e.row_rect(3));
    }

    /// Other problems (D-622: a failed test's line) show with the
    /// server's, each kept when the other is replaced.
    #[test]
    fn extra_diagnostics_join_the_servers() {
        let mut e = editor("a\nb\nc\n");
        let d = |line, error| EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line,
            start: 0,
            end: 1,
            message: "x".into(),
            error,
        };
        e.set_diagnostics(vec![d(0, true)]);
        let rects = e.set_extra_diagnostics(vec![d(2, false)]);
        assert!(rects.contains(&e.row_rect(2)));
        assert_eq!(e.diagnostics().len(), 2);
        e.set_diagnostics(Vec::new());
        assert_eq!(e.diagnostics(), [d(2, false)]);
        assert!(e.set_extra_diagnostics(vec![d(2, false)]).is_empty());
        e.set_extra_diagnostics(Vec::new());
        assert!(e.diagnostics().is_empty());
    }
}
