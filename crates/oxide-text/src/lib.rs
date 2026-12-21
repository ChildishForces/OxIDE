//! Text buffer: a rope, one selection, and grouped undo/redo.
//!
//! Positions are **char indices** into the rope (ropey's native unit).
//! Callers that need byte offsets within a line (shaping, carets) convert
//! with [`Buffer::line_col_to_byte`].
//!
//! Undo groups follow IntelliJ's feel: consecutive typing merges into one
//! step until you pause (1 s), move the caret, or type a newline;
//! consecutive deletes merge the same way.

use std::ops::Range;
use std::time::{Duration, Instant};

use std::cell::{Ref, RefCell};
use std::rc::Rc;

use ropey::Rope;

mod folded;
mod format;
pub mod smart;
pub use folded::{Folded, Region, WrapMap, wrap_line};
pub use format::{
    BinaryFormat, DecodeError, Encoding, FileFormat, Indent, LineEnding, binary_format, decode,
    detect_indent, detected_indent, encode, encode_or_text, read_text, register_binary_format,
};

/// The default indent width (spaces), when a file doesn't show its own.
pub const INDENT: usize = 4;
const MERGE_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// Characters typed in pairs (D-583, IntelliJ's smart keys): a typed
/// opener or quote gets its closer after the caret, a typed closer steps
/// over the one already there, Backspace in an empty pair deletes both,
/// and Enter between a pair puts the closer on a line of its own. The
/// language says which (none for a file no language owns).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    /// Openers and their closers, e.g. `('(', ')')`.
    pub brackets: Vec<(char, char)>,
    /// Quotes, each its own closer, e.g. `'"'`.
    pub quotes: Vec<char>,
    /// Typing an opener or quote over a selection surrounds it (IntelliJ's
    /// "Surround selection on typing quote or brace").
    pub surround: bool,
}

impl Pairs {
    /// Most languages': `()`, `[]`, `{}` and `"`, surrounding selections.
    pub fn code() -> Self {
        Self {
            brackets: vec![('(', ')'), ('[', ']'), ('{', '}')],
            quotes: vec!['"'],
            surround: true,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.brackets.is_empty() && self.quotes.is_empty()
    }

    fn closer(&self, open: char) -> Option<char> {
        self.brackets
            .iter()
            .find(|(o, _)| *o == open)
            .map(|(_, c)| *c)
            .or_else(|| self.quotes.contains(&open).then_some(open))
    }

    fn is_closer(&self, c: char) -> bool {
        self.brackets.iter().any(|(_, cl)| *cl == c)
    }
}

/// A language's own typing (D-583), before the usual pairs: given the
/// text, the caret (with no selection) and the character typed, the edits
/// to make instead, or `None` for the usual: a language's raw strings
/// pairing their delimiters, say.
pub type TypedHook = std::sync::Arc<dyn Fn(&Rope, usize, char) -> Option<Typed> + Send + Sync>;

/// A key a language may handle its own way (D-674): Markdown's lists
/// go on with Enter and indent with Tab, its tables move between cells
/// with Tab and grow a row with ⇧Enter, and they line up as you type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A character typed (before pairing).
    Char(char),
    Enter,
    /// Start New Line (⇧Enter).
    ShiftEnter,
    Tab,
    /// ⇧Tab.
    BackTab,
    Backspace,
}

/// A language's handling of a key (D-674): given the text, a caret's
/// selection (chars) and the key, the edits to make instead and where
/// the caret goes, or `None` for the usual.
pub type KeyHook = std::sync::Arc<dyn Fn(&Rope, Range<usize>, Key) -> Option<Typed> + Send + Sync>;

/// What a [`TypedHook`] does instead: `edits` (ranges in the text before
/// any of them, not overlapping) and where the caret goes after them all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    pub edits: Vec<(Range<usize>, String)>,
    pub caret: usize,
}

/// How a language's statements end, for Complete Current Statement
/// (D-587): the character that ends one (`;`), and the words that start a
/// statement taking a block (`if`, `fn`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Statements {
    pub end: Option<char>,
    pub blocks: Vec<String>,
}

/// Whether the caret, `col` chars into `line`, is inside a string quoted
/// by `q`: an odd number of unescaped `q`s before it.
fn in_quotes(line: &str, col: usize, q: char) -> bool {
    let mut escaped = false;
    let mut odd = false;
    for c in line.chars().take(col) {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == q {
            odd = !odd;
        }
    }
    odd
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp(usize),
    PageDown(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Typing,
    Delete,
    Other,
}

#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug)]
struct UndoGroup {
    edits: Vec<Edit>,
    /// Every caret before and after (the primary first, D-211).
    before: Vec<Selection>,
    after: Vec<Selection>,
    kind: EditKind,
    last: Instant,
}

/// One text change: replace a range of the text as it was just before
/// this change with `text`. Changes apply in order. The range is given two
/// ways: LSP's (line, UTF-16 column) for language servers, and bytes plus
/// (row, byte column) points for tree-sitter's incremental parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub start: (u32, u32),
    pub end: (u32, u32),
    pub text: String,
    pub start_byte: usize,
    pub old_end_byte: usize,
    /// (row, byte column).
    pub start_point: (usize, usize),
    pub old_end_point: (usize, usize),
}

/// Each line's length in chars (without its line ending), and how many
/// lines have each length: the longest is the last key.
struct LineWidths {
    lens: Vec<u32>,
    counts: std::collections::BTreeMap<u32, u32>,
}

impl LineWidths {
    fn new(rope: &Rope) -> Self {
        let mut w = Self {
            lens: Vec::new(),
            counts: Default::default(),
        };
        w.replace(rope, 0..0, 0..rope.len_lines());
        w
    }

    /// Lines `old` (before an edit) are now lines `new` of `rope`.
    fn replace(&mut self, rope: &Rope, old: Range<usize>, new: Range<usize>) {
        let old = old.start.min(self.lens.len())..old.end.min(self.lens.len());
        for &len in &self.lens[old.clone()] {
            if let std::collections::btree_map::Entry::Occupied(mut e) = self.counts.entry(len) {
                *e.get_mut() -= 1;
                if *e.get() == 0 {
                    e.remove();
                }
            }
        }
        let lens: Vec<u32> = new.map(|l| line_chars(rope, l) as u32).collect();
        for &len in &lens {
            *self.counts.entry(len).or_default() += 1;
        }
        self.lens.splice(old, lens);
    }

    fn longest(&self) -> usize {
        self.counts.keys().next_back().map_or(0, |&l| l as usize)
    }
}

/// Length of `line` in chars, without its line ending.
fn line_chars(rope: &Rope, line: usize) -> usize {
    let slice = rope.line(line);
    let mut n = slice.len_chars();
    while n > 0 && matches!(slice.char(n - 1), '\n' | '\r') {
        n -= 1;
    }
    n
}

/// The text a document's views share (D-106): the rope, undo history,
/// version, the change log for language servers and parsers, markers, and
/// a log of edits so each view can map its selection through edits made
/// in the others.
struct Text {
    rope: Rope,
    /// Changes since the last `take_changes`, when tracking (`None` = off).
    changes: Option<Vec<TextChange>>,
    undo: Vec<UndoGroup>,
    redo: Vec<UndoGroup>,
    /// Bumped on every text change.
    version: u64,
    /// The last change was typing or deleting a character at the caret.
    typed: bool,
    /// Every line's length, once asked for the longest (kept through
    /// edits after that).
    widths: Option<LineWidths>,
    read_only: bool,
    /// The version last saved (or loaded): every view of the text agrees
    /// whether it's modified.
    saved: u64,
    /// [`hash_text`] of the text as last saved (see `Buffer::mark_saved`):
    /// tells a file watcher's event for our own write from another app's.
    saved_hash: Option<u64>,
    /// The text as last saved and the splice number then (a rope clone
    /// shares its nodes, so this is cheap): what a check run on the saved
    /// file saw, for mapping its results to the text now.
    saved_text: Option<(Rope, u64)>,
    /// Char ranges that follow edits, like IntelliJ's range markers.
    markers: Vec<Option<Range<usize>>>,
    /// Every splice: (sequence number, range replaced, chars inserted).
    /// Views catch up from the number they last saw. Trimmed from the
    /// front; a view further behind just clamps its selection.
    log: std::collections::VecDeque<(u64, Range<usize>, usize)>,
    seq: u64,
    /// Line separator, encoding and indent (D-146), and as last saved: a
    /// changed separator is a change to save.
    format: FileFormat,
    saved_format: FileFormat,
    /// What types in pairs (D-583), for every view of the text.
    pairs: Pairs,
    /// How the language ends statements (D-587).
    statements: Statements,
    /// The language's own typing, if any (D-583).
    typed_hook: Option<TypedHook>,
    /// The language's own keys, if any (D-674).
    key_hook: Option<KeyHook>,
}

/// A view of a text buffer: its own selection (and the column it aims
/// for, and how typing groups into undo steps) over text that other views
/// may share ([`Buffer::share`]).
pub struct Buffer {
    doc: Rc<RefCell<Text>>,
    /// The primary caret: the newest, where typing shows and the view
    /// follows.
    pub sel: Selection,
    /// Column the caret wants when moving vertically through short lines.
    goal_col: Option<usize>,
    /// More carets (D-211), oldest first, each with its goal column.
    extra: Vec<(Selection, Option<usize>)>,
    /// Lines the view hides in folds (D-212): moves go by the rows shown.
    /// The view keeps it current.
    pub folded: Folded,
    /// A column selection past the end of short lines (D-213): the column
    /// their carets stand at, beyond the text. Typing pads them with spaces
    /// first; any other change of the carets ends it.
    virtual_col: Option<usize>,
    /// While a command runs at each caret in turn (`each_caret`): every
    /// caret before it, and whether its edits join the undo group the
    /// first one made.
    multi: Option<(Vec<Selection>, bool)>,
    /// Chars changed since the last `take_dirty`, in the current text:
    /// where to repaint after an edit away from the caret (undo, a fix,
    /// typing in another view of the same text).
    dirty: Option<Range<usize>>,
    /// Set by caret moves so the next edit starts a new undo group.
    break_group: bool,
    /// Chars changed since the last `take_wrap_dirty` (as `dirty`): the
    /// lines soft wrap must break again (D-217).
    wrap_dirty: Option<Range<usize>>,
    /// The last splice this view has mapped its selection through.
    seen: u64,
    /// CamelHumps (S23, IntelliJ's): word moves, Delete to Word Start and
    /// End stop at the humps of `camelCase` and `snake_case` words.
    pub camel_humps: bool,
    /// Virtual space (S23, IntelliJ's): a lone caret may stand past its
    /// line's end (→ there, ↑↓ keeping the column, a click); typing pads
    /// the line with spaces up to it.
    pub virtual_space: bool,
}

/// How many splices the log keeps.
const LOG_MAX: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Space,
    Punct,
}

fn class(c: char) -> CharClass {
    if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else if c.is_whitespace() {
        CharClass::Space
    } else {
        CharClass::Punct
    }
}

/// Whether a CamelHumps word part starts (`start`) or ends between `prev`
/// and `cur` (`next` after `cur`, or `'\0'`). Ported from IntelliJ
/// Community's `EditorActionUtil.isHumpBound` (Apache-2.0, see
/// `third-party/NOTICE-intellij.txt`; modified: Rust, chars instead of a text and an
/// offset).
fn hump_bound(prev: char, cur: char, next: char, start: bool) -> bool {
    let lower_or_digit = |c: char| c.is_lowercase() || c.is_ascii_digit();
    (lower_or_digit(prev) && cur.is_uppercase())
        || (start && prev == '_' && cur != '_')
        || (!start && prev != '_' && cur == '_')
        || (start && prev == '$' && cur.is_alphanumeric())
        || (!start && prev.is_alphanumeric() && cur == '$')
        || (prev.is_uppercase() && cur.is_uppercase() && next.is_lowercase())
}

/// Whether a CamelHumps stop is at char `i` of `chars` (`0 < i < len`).
fn hump_stop(chars: &[char], i: usize) -> bool {
    let next = chars.get(i + 1).copied().unwrap_or('\0');
    hump_bound(chars[i - 1], chars[i], next, true)
        || hump_bound(chars[i - 1], chars[i], next, false)
}

/// Where marker `m` goes when `edit` (chars, in the old text) is replaced
/// by `n` chars.
fn follow(m: Range<usize>, edit: Range<usize>, n: usize) -> Range<usize> {
    let (a, b) = (edit.start, edit.end);
    let moved = |p: usize| if p >= b { p - (b - a) + n } else { p };
    if a <= m.start && b >= m.end {
        // Covers it (or inserts into an empty one): it holds the new text.
        a..a + n
    } else if a >= m.start && b <= m.end {
        // Inside (including typing at either end): it grows or shrinks.
        m.start..m.end - (b - a) + n
    } else if b <= m.start {
        moved(m.start)..moved(m.end)
    } else if a >= m.end {
        m
    } else if a < m.start {
        // Overlaps its start.
        a + n..moved(m.end)
    } else {
        // Overlaps its end.
        m.start..a
    }
}

/// Where a selection's ends go, as carets, when `edit` is replaced by `n`
/// chars.
fn moved(s: Selection, edit: &Range<usize>, n: usize) -> Selection {
    let caret = |p: usize| follow(p..p, edit.clone(), n).end;
    Selection {
        anchor: caret(s.anchor),
        head: caret(s.head),
    }
}

/// A hash of `text`, comparable with [`Buffer::saved_hash`].
pub fn hash_text(text: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hasher::write(&mut h, text.as_bytes());
    std::hash::Hasher::finish(&h)
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            doc: Rc::new(RefCell::new(Text {
                rope: Rope::from_str(text),
                changes: None,
                undo: Vec::new(),
                redo: Vec::new(),
                version: 0,
                typed: false,
                widths: None,
                read_only: false,
                saved: 0,
                saved_hash: None,
                saved_text: None,
                markers: Vec::new(),
                log: std::collections::VecDeque::new(),
                seq: 0,
                format: FileFormat::default(),
                saved_format: FileFormat::default(),
                pairs: Pairs::default(),
                statements: Statements::default(),
                typed_hook: None,
                key_hook: None,
            })),
            sel: Selection::default(),
            goal_col: None,
            extra: Vec::new(),
            folded: Folded::default(),
            virtual_col: None,
            multi: None,
            dirty: None,
            wrap_dirty: None,
            break_group: true,
            seen: 0,
            camel_humps: false,
            virtual_space: false,
        }
    }

    /// Another view of the same text (a split, D-106): edits in either
    /// show in both, with one undo history. Its selection starts at this
    /// one's.
    pub fn share(&self) -> Self {
        Self {
            doc: self.doc.clone(),
            sel: self.sel,
            goal_col: None,
            extra: Vec::new(),
            folded: Folded::default(),
            virtual_col: None,
            multi: None,
            dirty: None,
            wrap_dirty: None,
            break_group: true,
            seen: self.doc.borrow().seq,
            camel_humps: self.camel_humps,
            virtual_space: self.virtual_space,
        }
    }

    /// Whether `other` views the same text.
    pub fn shares_text_with(&self, other: &Buffer) -> bool {
        Rc::ptr_eq(&self.doc, &other.doc)
    }

    /// Map this view's selection through edits made in other views since
    /// it last looked, and note where they changed the text (`take_dirty`).
    /// Views call it before using their selection; edits through this
    /// view keep it current themselves.
    pub fn catch_up(&mut self) {
        let d = self.doc.borrow();
        if self.seen == d.seq {
            return;
        }
        let first = d.log.front().map_or(d.seq + 1, |(n, ..)| *n);
        if self.seen + 1 < first {
            // Too far behind: keep what still fits.
            let len = d.rope.len_chars();
            let clamp = |s: Selection| Selection {
                anchor: s.anchor.min(len),
                head: s.head.min(len),
            };
            self.sel = clamp(self.sel);
            for (e, _) in &mut self.extra {
                *e = clamp(*e);
            }
            self.dirty = Some(0..len);
            self.wrap_dirty = Some(0..len);
        } else {
            for (_, range, n) in d.log.iter().filter(|(n, ..)| *n > self.seen) {
                self.sel = moved(self.sel, range, *n);
                for (e, _) in &mut self.extra {
                    *e = moved(*e, range, *n);
                }
                self.dirty = Some(grow(self.dirty.take(), range.clone(), *n));
                self.wrap_dirty = Some(grow(self.wrap_dirty.take(), range.clone(), *n));
            }
        }
        self.seen = d.seq;
        self.goal_col = None;
        self.break_group = true;
    }

    /// The number of the last splice (any view): with [`Buffer::map_from`],
    /// positions taken now can be mapped through later edits.
    pub fn splice_seq(&self) -> u64 {
        self.doc.borrow().seq
    }

    /// Where char `pos`, as of splice `since`, is now (moved by the edits
    /// since, as a caret would be). `None` if the log no longer reaches
    /// back that far.
    pub fn map_from(&self, since: u64, pos: usize) -> Option<usize> {
        let d = self.doc.borrow();
        let first = d.log.front().map_or(d.seq + 1, |(n, ..)| *n);
        if since < d.seq && since + 1 < first {
            return None;
        }
        let mut p = pos;
        for (_, range, n) in d.log.iter().filter(|(n, ..)| *n > since) {
            p = follow(p..p, range.clone(), *n).end;
        }
        Some(p.min(d.rope.len_chars()))
    }

    /// Bumped on every text change (in any view).
    pub fn version(&self) -> u64 {
        self.doc.borrow().version
    }

    /// The last change was typing or deleting a character at the caret,
    /// not an undo, paste or programmatic edit (what completion and
    /// Parameter Info react to).
    pub fn typed(&self) -> bool {
        self.doc.borrow().typed
    }

    /// Editing does nothing (e.g. library sources opened by navigation).
    pub fn read_only(&self) -> bool {
        self.doc.borrow().read_only
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.doc.borrow_mut().read_only = read_only;
    }

    /// Changed since it was last saved (or loaded), through any view.
    pub fn is_modified(&self) -> bool {
        let d = self.doc.borrow();
        d.version != d.saved
            || d.format.line_ending != d.saved_format.line_ending
            || d.format.encoding != d.saved_format.encoding
    }

    /// The file's line separator, encoding and indent (D-146).
    pub fn format(&self) -> FileFormat {
        self.doc.borrow().format
    }

    /// Change the format: the indent applies to editing from now on; a
    /// different line separator or BOM is a change to save (every view of
    /// the text shares it).
    pub fn set_format(&mut self, format: FileFormat) {
        self.doc.borrow_mut().format = format;
    }

    /// What types in pairs (D-583), for every view of the text.
    pub fn pairs(&self) -> Pairs {
        self.doc.borrow().pairs.clone()
    }

    pub fn set_pairs(&mut self, pairs: Pairs) {
        self.doc.borrow_mut().pairs = pairs;
    }

    /// How the language ends statements (D-587).
    pub fn set_statements(&mut self, statements: Statements) {
        self.doc.borrow_mut().statements = statements;
    }

    /// The brackets the smart commands read (D-587): the language's
    /// pairs', else the usual ones.
    fn brackets(&self) -> Vec<(char, char)> {
        let b = self.pairs().brackets;
        if b.is_empty() {
            smart::BRACKETS.to_vec()
        } else {
            b
        }
    }

    /// Move Caret to Matching Brace (D-587): to the bracket matching the
    /// one at (or just before) the caret. False if there's none.
    pub fn match_brace(&mut self) -> bool {
        let to = smart::matching_bracket(&self.rope(), self.caret(), &self.brackets());
        to.map(|at| self.set_caret(at, false)).is_some()
    }

    /// Move Caret to Code Block Start / End (D-587): the `{` of the block
    /// around the caret (pressed again, the one around that), or just
    /// past its `}`.
    pub fn block_edge(&mut self, end: bool) -> bool {
        let (rope, at, b) = (self.rope().clone(), self.caret(), self.brackets());
        let to = if end {
            smart::enclosing_close(&rope, at, &b, Some('}')).map(|i| i + 1)
        } else {
            smart::enclosing_open(&rope, at, &b, Some('{'))
        };
        to.map(|at| self.set_caret(at, false)).is_some()
    }

    /// Start New Line (⇧⏎) or Start New Line Before Current (⌥⌘⏎)
    /// (D-587): a line below (or above) each caret's, indented, wherever
    /// on its line the caret is.
    pub fn start_new_line(&mut self, above: bool) {
        self.each_caret(|b, _| {
            b.catch_up();
            if b.read_only() {
                return;
            }
            let line = b.char_to_line_col(b.sel.head).0;
            if above {
                let text = b.line(line);
                let indent: String = text
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                let start = b.line_col_to_char(line, 0);
                b.sel = Selection::caret(start);
                b.replace(start..start, &format!("{indent}\n"), EditKind::Other);
                b.land(Selection::caret(start + indent.chars().count()));
            } else {
                let end = b.line_col_to_char(line, b.line_len(line));
                b.sel = Selection::caret(end);
                b.newline_one();
            }
        });
    }

    /// Move Element Left / Right (D-587): the comma-separated element at
    /// the caret (an argument, a parameter, an array's item) swapped with
    /// the one before or after it, the caret going with it. False if
    /// there's no neighbour.
    pub fn move_element(&mut self, forward: bool) -> bool {
        self.catch_up();
        if self.read_only() || !self.sel.is_empty() || !self.extra.is_empty() {
            return false;
        }
        let at = self.caret();
        let found = smart::element_and_neighbour(&self.rope(), at, &self.brackets(), forward);
        let Some((this, other)) = found else {
            return false;
        };
        let (first, second) = if forward {
            (this.clone(), other.clone())
        } else {
            (other.clone(), this.clone())
        };
        let (a, gap, b) = {
            let rope = self.rope();
            (
                rope.slice(first.clone()).to_string(),
                rope.slice(first.end..second.start).to_string(),
                rope.slice(second.clone()).to_string(),
            )
        };
        self.replace(
            first.start..second.end,
            &format!("{b}{gap}{a}"),
            EditKind::Other,
        );
        // The caret stays on its element, where that went.
        let offset = at - this.start;
        let moved_to = if forward {
            first.start + b.chars().count() + gap.chars().count()
        } else {
            first.start
        };
        self.land(Selection::caret(moved_to + offset));
        self.break_group = true;
        true
    }

    /// Complete Current Statement (⇧⌘⏎, D-587): on the caret's line, close
    /// the brackets it leaves open; give a statement starting with a block
    /// word (`if`, `fn`) its block, the caret inside; else end it (`;`)
    /// and put the caret at its end. A line already complete gets a new
    /// line after it.
    pub fn complete_statement(&mut self) {
        let st = self.doc.borrow().statements.clone();
        let brackets = self.brackets();
        self.each_caret(|b, _| {
            b.catch_up();
            if b.read_only() {
                return;
            }
            let line = b.char_to_line_col(b.sel.head).0;
            let text = b.line(line);
            let trimmed = text.trim_end();
            let start = b.line_col_to_char(line, 0);
            let end = start + trimmed.chars().count();
            let line_end = start + text.chars().count();
            let mut add = smart::unclosed(trimmed, &brackets);
            let body = trimmed.trim_start();
            let word: String = body
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let completed = format!("{trimmed}{add}");
            let opens_block =
                st.blocks.contains(&word) && !completed.contains('{') && !completed.ends_with(';');
            let opened = trimmed.ends_with('{');
            if opens_block {
                add.push_str(" {}");
            } else if opened {
                // A block already opened: into it.
            } else if let Some(e) = st.end
                && !body.is_empty()
                && !completed.ends_with([e, ',', '{', '}'])
            {
                add.push(e);
            }
            if add.is_empty() && !opened {
                b.sel = Selection::caret(line_end);
                b.newline_one();
                return;
            }
            b.replace(end..line_end, &add, EditKind::Other);
            let new_end = end + add.chars().count();
            if opens_block || opened {
                // Between the braces: Enter splits them.
                let caret = if opens_block { new_end - 1 } else { end };
                b.sel = Selection::caret(caret);
                b.newline_one();
            } else {
                b.land(Selection::caret(new_end));
            }
            b.break_group = true;
        });
    }

    /// Paste, the way the keyboard's ⌘V does in code (D-587): a line
    /// copied whole (`linewise`, copied with nothing selected) goes in
    /// above the caret's line; several lines move to the caret line's
    /// indent, keeping their own relative to each other. In a file no
    /// language owns (no pairs), as [`Buffer::paste`].
    pub fn paste_smart(&mut self, text: &str, linewise: bool) {
        if self.pairs().is_empty() {
            self.paste(text);
            return;
        }
        if linewise && self.selections().iter().all(Selection::is_empty) {
            self.each_caret(|b, _| {
                b.catch_up();
                if b.read_only() {
                    return;
                }
                let (line, col) = b.char_to_line_col(b.sel.head);
                let start = b.line_col_to_char(line, 0);
                b.replace(start..start, text, EditKind::Other);
                let n = text.chars().count();
                b.land(Selection::caret(start + n + col));
                b.break_group = true;
            });
            return;
        }
        if !text.contains('\n') {
            self.paste(text);
            return;
        }
        let text = text.to_string();
        self.each_caret(|b, _| {
            b.catch_up();
            if b.read_only() {
                return;
            }
            let (line, col) = b.char_to_line_col(b.sel.range().start);
            let full = b.line(line);
            let before: String = full.chars().take(col).collect();
            let indent: String = full
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let pasted = smart::reindent_pasted(&text, &before, &indent);
            b.replace(b.sel.range(), &pasted, EditKind::Other);
            b.break_group = true;
        });
    }

    /// Strip trailing spaces (D-593), as saving does: off every line
    /// (`all`), or off those changed since the text was last saved (all of
    /// them if it never was); never off the carets' lines when
    /// `keep_caret_lines`. One undo step; the caret stays where it was in
    /// its text. Returns whether anything went.
    pub fn strip_trailing_spaces(&mut self, all: bool, keep_caret_lines: bool) -> bool {
        self.catch_up();
        if self.read_only() {
            return false;
        }
        let lines: Vec<usize> = if all {
            (0..self.line_count()).collect()
        } else {
            match self.saved_text() {
                Some((saved, _)) => smart::changed_lines(&saved.to_string(), &self.text()),
                None => (0..self.line_count()).collect(),
            }
        };
        let keep: Vec<usize> = if keep_caret_lines {
            self.selections()
                .iter()
                .map(|s| self.char_to_line_col(s.head).0)
                .collect()
        } else {
            Vec::new()
        };
        let lines: Vec<usize> = lines.into_iter().filter(|l| !keep.contains(l)).collect();
        let cuts = smart::trailing_space_edits(&self.rope(), &lines);
        if cuts.is_empty() {
            return false;
        }
        let caret = self.caret();
        let before: usize = cuts
            .iter()
            .map(|r| r.end.min(caret).saturating_sub(r.start))
            .sum();
        let edits = cuts.into_iter().map(|r| (r, String::new())).collect();
        self.apply_edits(edits, caret - before);
        true
    }

    /// End the text with a line break (`true`) or without one (S21:
    /// EditorConfig's `insert_final_newline`), as an edit. Whether it
    /// changed.
    pub fn set_final_newline(&mut self, on: bool) -> bool {
        self.catch_up();
        if self.read_only() {
            return false;
        }
        let (n, ends_with_break, start) = {
            let rope = self.rope();
            let n = rope.len_chars();
            let mut start = n;
            while start > 0 && matches!(rope.char(start - 1), '\n' | '\r') {
                start -= 1;
            }
            (n, n > 0 && rope.char(n - 1) == '\n', start)
        };
        let caret = self.caret();
        if on {
            if n == 0 || ends_with_break {
                return false;
            }
            // Line breaks are `\n` in the text; saving writes the file's.
            self.apply_edits(vec![(n..n, "\n".to_string())], caret);
        } else {
            if start == n {
                return false;
            }
            self.apply_edits(vec![(start..n, String::new())], caret.min(start));
        }
        true
    }

    /// The language's own typing (D-583), for every view of the text.
    pub fn set_typed_hook(&mut self, hook: Option<TypedHook>) {
        self.doc.borrow_mut().typed_hook = hook;
    }

    /// The language's own keys (D-674), for every view of the text.
    pub fn set_key_hook(&mut self, hook: Option<KeyHook>) {
        self.doc.borrow_mut().key_hook = hook;
    }

    /// Whether the language handles keys of its own (D-674).
    pub fn has_key_hook(&self) -> bool {
        self.doc.borrow().key_hook.is_some()
    }

    /// `key` at each caret, as the language handles it (D-674): whether
    /// it did at any (where it didn't, nothing happens).
    pub fn key(&mut self, key: Key) -> bool {
        if !self.has_key_hook() {
            return false;
        }
        let mut any = false;
        self.each_caret(|b, _| any |= b.hook_key(key));
        any
    }

    /// `key` at this caret as the language's hook has it, if it does.
    fn hook_key(&mut self, key: Key) -> bool {
        self.catch_up();
        if self.read_only() {
            return false;
        }
        let Some(hook) = self.doc.borrow().key_hook.clone() else {
            return false;
        };
        let Some(mut t) = hook(&self.rope(), self.sel.range(), key) else {
            return false;
        };
        let kind = if matches!(key, Key::Char(_)) {
            EditKind::Typing
        } else {
            EditKind::Other
        };
        // Back to front, so each range is still where it was.
        t.edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, text) in &t.edits {
            self.replace(r.clone(), text, kind);
        }
        if matches!(key, Key::Char(_)) {
            self.doc.borrow_mut().typed = true;
        }
        self.land(Selection::caret(t.caret.min(self.len_chars())));
        true
    }

    /// The text as it is now has been saved (or is what's on disk, after
    /// loading it). Hashes it, for [`Buffer::saved_hash`].
    pub fn mark_saved(&mut self) {
        let mut d = self.doc.borrow_mut();
        d.saved = d.version;
        d.saved_format = d.format;
        let mut h = std::hash::DefaultHasher::new();
        for chunk in d.rope.chunks() {
            std::hash::Hasher::write(&mut h, chunk.as_bytes());
        }
        d.saved_hash = Some(std::hash::Hasher::finish(&h));
        d.saved_text = Some((d.rope.clone(), d.seq));
    }

    /// The text when `mark_saved` was last called, and the splice number
    /// then (for [`Buffer::map_from`]).
    pub fn saved_text(&self) -> Option<(Rope, u64)> {
        self.doc.borrow().saved_text.clone()
    }

    /// [`hash_text`] of the text when `mark_saved` was last called.
    pub fn saved_hash(&self) -> Option<u64> {
        self.doc.borrow().saved_hash
    }

    /// Start recording changes for [`Buffer::take_changes`] (e.g. for a
    /// language server's incremental `didChange`).
    pub fn track_changes(&mut self) {
        self.doc.borrow_mut().changes.get_or_insert_with(Vec::new);
    }

    /// The changes since the last call, in order. Empty when not tracking.
    /// Shared by the text's views: drain it from one of them.
    pub fn take_changes(&mut self) -> Vec<TextChange> {
        self.doc
            .borrow_mut()
            .changes
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// (line, UTF-16 column) of char index `at`.
    pub fn utf16_position(&self, at: usize) -> (u32, u32) {
        utf16_position(&self.doc.borrow().rope, at)
    }

    /// Char index of (line, UTF-16 column), clamped to the line.
    pub fn char_at_utf16(&self, line: u32, col: u32) -> usize {
        let d = self.doc.borrow();
        let rope = &d.rope;
        let line = (line as usize).min(rope.len_lines().saturating_sub(1));
        let start = rope.line_to_char(line);
        let mut units = 0u32;
        for (i, c) in rope.line(line).chars().enumerate() {
            if units >= col || c == '\n' || c == '\r' {
                return start + i;
            }
            units += c.len_utf16() as u32;
        }
        start + rope.line(line).len_chars()
    }

    /// Replace chars `range` with `text` in the rope, recording the change
    /// if tracking. All text mutation goes through here.
    fn splice(&mut self, range: Range<usize>, text: &str) {
        self.catch_up();
        let n = text.chars().count();
        {
            let mut d = self.doc.borrow_mut();
            let d = &mut *d;
            if d.changes.is_some() {
                // Positions are computed on the text before this change.
                let rope = &d.rope;
                let point = |at: usize| {
                    let line = rope.char_to_line(at);
                    (line, rope.char_to_byte(at) - rope.line_to_byte(line))
                };
                let change = TextChange {
                    start: utf16_position(rope, range.start),
                    end: utf16_position(rope, range.end),
                    text: text.to_string(),
                    start_byte: rope.char_to_byte(range.start),
                    old_end_byte: rope.char_to_byte(range.end),
                    start_point: point(range.start),
                    old_end_point: point(range.end),
                };
                if let Some(changes) = &mut d.changes {
                    changes.push(change);
                }
            }
            let lines = d.widths.is_some().then(|| {
                (
                    d.rope.char_to_line(range.start),
                    d.rope.char_to_line(range.end),
                )
            });
            d.rope.remove(range.clone());
            d.rope.insert(range.start, text);
            if let (Some(w), Some((first, last))) = (&mut d.widths, lines) {
                let new_last = d.rope.char_to_line(range.start + n);
                w.replace(&d.rope, first..last + 1, first..new_last + 1);
            }
            d.typed = false;
            for m in d.markers.iter_mut().flatten() {
                *m = follow(m.clone(), range.clone(), n);
            }
            // This view's other carets move with it (taken out while a
            // command runs at each one, which maps them itself).
            for (e, _) in &mut self.extra {
                *e = moved(*e, &range, n);
            }
            d.seq += 1;
            let seq = d.seq;
            d.log.push_back((seq, range.clone(), n));
            if d.log.len() > LOG_MAX {
                d.log.pop_front();
            }
            self.seen = seq;
        }
        self.wrap_dirty = Some(grow(self.wrap_dirty.take(), range.clone(), n));
        self.dirty = Some(grow(self.dirty.take(), range, n));
    }

    /// The chars changed since the last call (in the current text), if
    /// any.
    pub fn take_dirty(&mut self) -> Option<Range<usize>> {
        self.dirty.take()
    }

    /// The chars changed since the last call, for soft wrap (D-217).
    pub fn take_wrap_dirty(&mut self) -> Option<Range<usize>> {
        self.catch_up();
        self.wrap_dirty.take()
    }

    /// Run `f` with every line's length in chars (without its ending),
    /// kept through edits (D-205).
    pub fn with_line_lengths<R>(&self, f: impl FnOnce(&[u32]) -> R) -> R {
        let mut d = self.doc.borrow_mut();
        let d = &mut *d;
        let w = d.widths.get_or_insert_with(|| LineWidths::new(&d.rope));
        f(&w.lens)
    }

    /// Track `range` (chars) through later edits. Typing at either end of
    /// it, or into an empty one, grows it; replacing it all leaves it
    /// around the replacement. Markers belong to the text: every view
    /// sees them.
    pub fn add_marker(&mut self, range: Range<usize>) -> usize {
        let mut d = self.doc.borrow_mut();
        // Reuse a removed one's slot.
        if let Some(i) = d.markers.iter().position(Option::is_none) {
            d.markers[i] = Some(range);
            return i;
        }
        d.markers.push(Some(range));
        d.markers.len() - 1
    }

    /// Forget marker `id` (its slot may be reused).
    pub fn remove_marker(&mut self, id: usize) {
        if let Some(m) = self.doc.borrow_mut().markers.get_mut(id) {
            *m = None;
        }
    }

    pub fn marker(&self, id: usize) -> Option<Range<usize>> {
        self.doc.borrow().markers.get(id).cloned().flatten()
    }

    /// Replace several char ranges at once (positions in the text before
    /// any of them; they must not overlap), as one undo step. The caret
    /// goes to `caret`, given in the text after them.
    pub fn apply_edits(&mut self, mut edits: Vec<(Range<usize>, String)>, caret: usize) {
        self.catch_up();
        if self.read_only() || edits.is_empty() {
            return;
        }
        let before = self.selections();
        // Back to front, so earlier positions stay valid.
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut done = Vec::with_capacity(edits.len());
        for (range, text) in edits {
            let removed = self.rope().slice(range.clone()).to_string();
            self.splice(range.clone(), &text);
            done.push(Edit {
                at: range.start,
                removed,
                inserted: text,
            });
        }
        self.sel = Selection::caret(caret.min(self.len_chars()));
        self.goal_col = None;
        let mut d = self.doc.borrow_mut();
        d.version += 1;
        d.redo.clear();
        let after = std::iter::once(self.sel)
            .chain(self.extra.iter().map(|(e, _)| *e))
            .collect();
        d.undo.push(UndoGroup {
            edits: done,
            before,
            after,
            kind: EditKind::Other,
            last: Instant::now(),
        });
        self.break_group = true;
    }

    /// Replace several char ranges (as [`Buffer::apply_edits`]) as part of
    /// the last undo step, the carets moving with the text: what follows
    /// from an edit just made (a live template's linked occurrences,
    /// D-627), undone with it. Typing after it still joins that step.
    pub fn apply_edits_joined(&mut self, mut edits: Vec<(Range<usize>, String)>) {
        self.catch_up();
        if self.read_only() || edits.is_empty() {
            return;
        }
        if self.doc.borrow().undo.is_empty() {
            let caret = self.caret();
            return self.apply_edits(edits, caret);
        }
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut done = Vec::with_capacity(edits.len());
        for (range, text) in edits {
            let removed = self.rope().slice(range.clone()).to_string();
            self.splice(range.clone(), &text);
            let n = text.chars().count();
            self.sel = moved(self.sel, &range, n);
            for (e, _) in &mut self.extra {
                *e = moved(*e, &range, n);
            }
            done.push(Edit {
                at: range.start,
                removed,
                inserted: text,
            });
        }
        let after: Vec<Selection> = std::iter::once(self.sel)
            .chain(self.extra.iter().map(|(e, _)| *e))
            .collect();
        let mut d = self.doc.borrow_mut();
        d.version += 1;
        d.redo.clear();
        if let Some(g) = d.undo.last_mut() {
            g.edits.extend(done);
            g.after = after;
        }
    }

    /// The text. (Borrowed: don't hold it across an edit.)
    pub fn rope(&self) -> Ref<'_, Rope> {
        Ref::map(self.doc.borrow(), |d| &d.rope)
    }

    pub fn text(&self) -> String {
        self.rope().to_string()
    }

    pub fn len_chars(&self) -> usize {
        self.rope().len_chars()
    }

    pub fn line_count(&self) -> usize {
        self.rope().len_lines()
    }

    /// Line text without its line ending.
    pub fn line(&self, line: usize) -> String {
        let mut s = self.rope().line(line).to_string();
        while s.ends_with('\n') || s.ends_with('\r') {
            s.pop();
        }
        s
    }

    /// Length of a line in chars, excluding the line ending.
    pub fn line_len(&self, line: usize) -> usize {
        line_chars(&self.rope(), line)
    }

    /// Length in chars of the longest line. O(lines) the first time; then
    /// kept up to date by each edit, for the lines it touched (D-205).
    pub fn longest_line_chars(&self) -> usize {
        let mut d = self.doc.borrow_mut();
        let d = &mut *d;
        d.widths
            .get_or_insert_with(|| LineWidths::new(&d.rope))
            .longest()
    }

    pub fn char_to_line_col(&self, at: usize) -> (usize, usize) {
        let rope = self.rope();
        let line = rope.char_to_line(at);
        (line, at - rope.line_to_char(line))
    }

    pub fn line_col_to_char(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.line_count() - 1);
        let len = self.line_len(line);
        self.rope().line_to_char(line) + col.min(len)
    }

    /// Byte offset of char column `col` within `line`'s text.
    pub fn line_col_to_byte(&self, line: usize, col: usize) -> usize {
        let rope = self.rope();
        let slice = rope.line(line);
        slice.char_to_byte(col.min(slice.len_chars()))
    }

    /// Char column of byte offset `byte` within `line`'s text.
    pub fn line_byte_to_col(&self, line: usize, byte: usize) -> usize {
        let rope = self.rope();
        let slice = rope.line(line);
        slice.byte_to_char(byte.min(slice.len_bytes()))
    }

    pub fn caret(&self) -> usize {
        self.sel.head.min(self.len_chars())
    }

    /// The selected chars (empty at the caret), clamped to the text.
    pub fn selected_range(&self) -> std::ops::Range<usize> {
        let len = self.len_chars();
        let r = self.sel.range();
        r.start.min(len)..r.end.min(len)
    }

    pub fn selected_text(&self) -> String {
        let len = self.len_chars();
        let r = self.sel.range();
        self.rope()
            .slice(r.start.min(len)..r.end.min(len))
            .to_string()
    }

    pub fn can_undo(&self) -> bool {
        !self.doc.borrow().undo.is_empty()
    }

    // ── Carets (D-211) ──────────────────────────────────────────────────

    /// Every caret: the primary first, then the others oldest first.
    pub fn selections(&self) -> Vec<Selection> {
        std::iter::once(self.sel)
            .chain(self.extra.iter().map(|(e, _)| *e))
            .collect()
    }

    /// Every caret in the text's order, clamped to it (for drawing).
    pub fn carets_in_order(&self) -> Vec<Selection> {
        let len = self.len_chars();
        let mut all: Vec<Selection> = self
            .selections()
            .into_iter()
            .map(|s| Selection {
                anchor: s.anchor.min(len),
                head: s.head.min(len),
            })
            .collect();
        all.sort_by_key(|s| (s.range().start, s.range().end));
        all
    }

    /// There are carets besides the primary one.
    pub fn has_extra_carets(&self) -> bool {
        !self.extra.is_empty()
    }

    /// Add carets at `at` (chars) besides the primary, as the oldest (a
    /// completion applied at every caret puts them back after its edit).
    pub fn add_carets(&mut self, at: impl IntoIterator<Item = usize>) {
        self.catch_up();
        let len = self.len_chars();
        let mut carets: Vec<(Selection, Option<usize>, usize)> = at
            .into_iter()
            .enumerate()
            .map(|(i, p)| (Selection::caret(p.min(len)), None, i))
            .collect();
        let base = carets.len();
        carets.extend(
            self.aged()
                .into_iter()
                .map(|(s, g, age)| (s, g, base + age)),
        );
        self.set_carets(carets);
    }

    /// Select `all` (chars), the first the primary (D-675: a table
    /// column's cells).
    pub fn set_selections(&mut self, all: &[Selection]) {
        self.catch_up();
        self.virtual_col = None;
        self.restore(all);
        self.break_group = true;
    }

    /// Keep only the primary caret (Escape).
    pub fn clear_extra_carets(&mut self) {
        self.extra.clear();
        self.break_group = true;
    }

    /// Set every caret (the primary first), as undo and redo do.
    fn restore(&mut self, all: &[Selection]) {
        let len = self.len_chars();
        let clamp = |s: &Selection| Selection {
            anchor: s.anchor.min(len),
            head: s.head.min(len),
        };
        self.sel = all.first().map_or(Selection::default(), clamp);
        self.extra = all.iter().skip(1).map(|s| (clamp(s), None)).collect();
        self.goal_col = None;
    }

    /// Set the carets from `(selection, goal, age)`: carets that overlap
    /// (or meet, if one is empty) become one, the newest is the primary.
    fn set_carets(&mut self, mut carets: Vec<(Selection, Option<usize>, usize)>) {
        self.virtual_col = None;
        carets.sort_by_key(|(s, ..)| (s.range().start, s.range().end));
        let mut merged: Vec<(Selection, Option<usize>, usize)> = Vec::with_capacity(carets.len());
        for c in carets {
            let r = c.0.range();
            if let Some(last) = merged.last_mut() {
                let l = last.0.range();
                let meets = r.start < l.end
                    || r == l
                    || (r.start == l.end && (r.is_empty() || l.is_empty()));
                if meets {
                    let (start, end) = (l.start.min(r.start), l.end.max(r.end));
                    // The newer one's direction and goal.
                    let newer = if c.2 > last.2 { &c } else { &*last };
                    let forward = newer.0.head >= newer.0.anchor;
                    let (goal, age) = (newer.1, newer.2.max(last.2));
                    *last = (
                        if forward {
                            Selection {
                                anchor: start,
                                head: end,
                            }
                        } else {
                            Selection {
                                anchor: end,
                                head: start,
                            }
                        },
                        goal,
                        age,
                    );
                    continue;
                }
            }
            merged.push(c);
        }
        merged.sort_by_key(|c| c.2);
        let (sel, goal, _) = merged.pop().unwrap_or_default();
        self.sel = sel;
        self.goal_col = goal;
        self.extra = merged.into_iter().map(|(s, g, _)| (s, g)).collect();
    }

    /// The carets with their goals and ages (the primary newest).
    fn aged(&self) -> Vec<(Selection, Option<usize>, usize)> {
        let n = self.extra.len();
        self.extra
            .iter()
            .enumerate()
            .map(|(i, (s, g))| (*s, *g, i))
            .chain(std::iter::once((self.sel, self.goal_col, n)))
            .collect()
    }

    /// Run `op` at each caret, from the last in the text to the first,
    /// each time with that caret as `sel` and `k` its place in the text's
    /// order; the others move with its edits. Its edits are one undo step,
    /// which restores every caret.
    fn each_caret(&mut self, mut op: impl FnMut(&mut Self, usize)) {
        self.catch_up();
        self.virtual_col = None;
        if self.extra.is_empty() {
            op(self, 0);
            return;
        }
        let before = self.selections();
        let version = self.version();
        let mut carets = self.aged();
        carets.sort_by_key(|(s, ..)| (s.range().start, s.range().end));
        // Taken out: `splice` would move them too.
        self.extra.clear();
        self.multi = Some((before, false));
        for k in (0..carets.len()).rev() {
            (self.sel, self.goal_col) = (carets[k].0, carets[k].1);
            let seq = self.doc.borrow().seq;
            op(self, k);
            (carets[k].0, carets[k].1) = (self.sel, self.goal_col);
            let d = self.doc.borrow();
            for (_, range, n) in d.log.iter().filter(|(at, ..)| *at > seq) {
                for (j, c) in carets.iter_mut().enumerate() {
                    if j != k {
                        c.0 = moved(c.0, range, *n);
                    }
                }
            }
        }
        self.multi = None;
        self.set_carets(carets);
        if self.version() != version {
            let after = self.selections();
            if let Some(g) = self.doc.borrow_mut().undo.last_mut() {
                g.after = after;
            }
        }
    }

    /// ⌥⇧-click: a caret at `at`, or remove the one there (unless it's
    /// the only one).
    pub fn toggle_caret(&mut self, at: usize) {
        self.catch_up();
        let at = at.min(self.len_chars());
        let mut carets = self.aged();
        let hit = |s: &Selection| {
            let r = s.range();
            r.start <= at && at <= r.end
        };
        if carets.len() > 1 && carets.iter().any(|(s, ..)| hit(s)) {
            carets.retain(|(s, ..)| !hit(s));
            if carets.is_empty() {
                return;
            }
        } else {
            let age = carets.len();
            carets.push((Selection::caret(at), None, age));
        }
        self.set_carets(carets);
        self.break_group = true;
    }

    /// The primary selection's head to `head`, the other carets kept (S23:
    /// ⌥⇧-drag adding a selection).
    pub fn extend_primary(&mut self, head: usize) {
        self.catch_up();
        self.sel.head = head.min(self.len_chars());
        let carets = self.aged();
        self.set_carets(carets);
        self.break_group = true;
    }

    /// Add the word at `at` as a selection, the others kept (S23:
    /// ⌥⇧-double-click); a caret just put there by the first click goes.
    pub fn add_word_selection(&mut self, at: usize) {
        self.catch_up();
        let (start, end) = self.word_bounds(at);
        let mut carets = self.aged();
        carets.retain(|(s, ..)| !(s.is_empty() && start <= s.head && s.head <= end));
        let age = carets.len();
        carets.push((
            Selection {
                anchor: start,
                head: end,
            },
            None,
            age,
        ));
        self.set_carets(carets);
        self.break_group = true;
    }

    /// A column selection from `anchor` to `head` (as [`Self::column_select`])
    /// added to the selections `keep` (S23: ⌥⇧⌘-drag, another
    /// rectangular block).
    pub fn column_select_keeping(
        &mut self,
        keep: &[Selection],
        anchor: (usize, usize),
        head: (usize, usize),
    ) {
        self.column_select(anchor, head);
        let vc = self.virtual_col;
        let len = self.len_chars();
        let mut carets: Vec<(Selection, Option<usize>, usize)> = keep
            .iter()
            .enumerate()
            .map(|(i, s)| {
                (
                    Selection {
                        anchor: s.anchor.min(len),
                        head: s.head.min(len),
                    },
                    None,
                    i,
                )
            })
            .collect();
        let base = carets.len();
        carets.extend(self.aged().into_iter().map(|(s, g, a)| (s, g, base + a)));
        self.set_carets(carets);
        self.virtual_col = vc;
        self.break_group = true;
    }

    /// Clone Caret Above / Below: a caret on the line above the first
    /// caret (or below the last), at its goal column.
    pub fn clone_caret(&mut self, below: bool) {
        self.catch_up();
        let order = self.carets_in_order();
        let Some(edge) = (if below { order.last() } else { order.first() }).copied() else {
            return;
        };
        let (line, col) = self.char_to_line_col(edge.head);
        let goal = self
            .aged()
            .iter()
            .find(|(s, ..)| *s == edge)
            .and_then(|(_, g, _)| *g)
            .unwrap_or(col);
        let target = if below {
            line + 1
        } else {
            match line.checked_sub(1) {
                Some(l) => l,
                None => return,
            }
        };
        if target >= self.line_count() {
            return;
        }
        let at = self.line_col_to_char(target, goal);
        let mut carets = self.aged();
        let age = carets.len();
        carets.push((Selection::caret(at), Some(goal), age));
        self.set_carets(carets);
        self.break_group = true;
    }

    /// ⌥⇧G, Add Carets to Ends of Selected Lines: a caret at the end of
    /// each line each selection covers (a caret's own line otherwise).
    pub fn carets_to_line_ends(&mut self) {
        self.catch_up();
        let mut carets = Vec::new();
        for s in self.carets_in_order() {
            let r = s.range();
            let first = self.rope().char_to_line(r.start);
            let mut last = self.rope().char_to_line(r.end);
            // A selection ending at a line's start doesn't take that line.
            if last > first && self.rope().line_to_char(last) == r.end {
                last -= 1;
            }
            for line in first..=last {
                let end = self.rope().line_to_char(line) + self.line_len(line);
                let age = carets.len();
                carets.push((Selection::caret(end), None, age));
            }
        }
        if !carets.is_empty() {
            self.set_carets(carets);
        }
        self.break_group = true;
    }

    /// ⌃G, Add Selection for Next Occurrence: the word at the caret first;
    /// then the next match of the primary's text (whole words, if it's a
    /// word), wrapping round, as the new primary. False if none is left.
    pub fn add_next_occurrence(&mut self) -> bool {
        self.catch_up();
        if self.sel.is_empty() {
            let (a, b) = self.word_bounds(self.sel.head);
            if a == b || !self.extra.is_empty() {
                return false;
            }
            self.sel = Selection { anchor: a, head: b };
            self.break_group = true;
            return true;
        }
        let r = self.sel.range();
        let taken: Vec<Range<usize>> = self.selections().iter().map(Selection::range).collect();
        let found = self.occurrences(r.clone());
        // The first after the primary not yet selected, else from the top.
        let next = found
            .iter()
            .filter(|m| m.start >= r.end)
            .chain(found.iter().filter(|m| m.start < r.start))
            .find(|m| !taken.contains(m))
            .cloned();
        let Some(m) = next else {
            return false;
        };
        let mut carets = self.aged();
        let age = carets.len();
        carets.push((
            Selection {
                anchor: m.start,
                head: m.end,
            },
            None,
            age,
        ));
        self.set_carets(carets);
        self.break_group = true;
        true
    }

    /// ⌃⇧G, Unselect Occurrence: drop the newest caret (the primary); the
    /// one before becomes the primary.
    pub fn remove_newest_caret(&mut self) -> bool {
        self.catch_up();
        let Some((sel, goal)) = self.extra.pop() else {
            return false;
        };
        self.sel = sel;
        self.goal_col = goal;
        self.break_group = true;
        true
    }

    /// ⌃⌘G, Select All Occurrences of the primary's text (the word at the
    /// caret, if none); the primary stays where it was.
    pub fn select_all_occurrences(&mut self) {
        self.catch_up();
        if self.sel.is_empty() {
            let (a, b) = self.word_bounds(self.sel.head);
            if a == b {
                return;
            }
            self.sel = Selection { anchor: a, head: b };
        }
        let r = self.sel.range();
        let found = self.occurrences(r.clone());
        let mut carets: Vec<(Selection, Option<usize>, usize)> = found
            .into_iter()
            .filter(|m| *m != r)
            .enumerate()
            .map(|(i, m)| {
                (
                    Selection {
                        anchor: m.start,
                        head: m.end,
                    },
                    None,
                    i,
                )
            })
            .collect();
        let age = carets.len();
        carets.push((self.sel, None, age));
        self.set_carets(carets);
        self.break_group = true;
    }

    /// Where the text in `like` (chars) appears, in order, not overlapping:
    /// whole words only if it is one.
    fn occurrences(&self, like: Range<usize>) -> Vec<Range<usize>> {
        let rope = self.rope();
        let needle = rope.slice(like.clone()).to_string();
        if needle.is_empty() {
            return Vec::new();
        }
        let words = self.word_bounds(like.start) == (like.start, like.end)
            && needle.chars().all(|c| class(c) == CharClass::Word);
        let text = rope.to_string();
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(i) = text[from..].find(&needle) {
            let start = from + i;
            let end = start + needle.len();
            from = end;
            if words {
                let before = text[..start].chars().next_back();
                let after = text[end..].chars().next();
                if before.is_some_and(|c| class(c) == CharClass::Word)
                    || after.is_some_and(|c| class(c) == CharClass::Word)
                {
                    continue;
                }
            }
            out.push(rope.byte_to_char(start)..rope.byte_to_char(end));
        }
        out
    }

    /// ⌥-drag, column selection: on each line from `anchor`'s to `head`'s
    /// (line, column in chars), the columns between them, clamped to the
    /// line; the head's line is the primary.
    pub fn column_select(&mut self, anchor: (usize, usize), head: (usize, usize)) {
        self.catch_up();
        let last = self.line_count().saturating_sub(1);
        let (a, h) = (anchor.0.min(last), head.0.min(last));
        let lines: Vec<usize> = if a <= h {
            (a..=h).collect()
        } else {
            (h..=a).rev().collect()
        };
        let carets = lines
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let at = |col: usize| self.line_col_to_char(line, col);
                (
                    Selection {
                        anchor: at(anchor.1),
                        head: at(head.1),
                    },
                    Some(head.1),
                    i,
                )
            })
            .collect();
        self.set_carets(carets);
        // Past a short line's end: its caret stands at the column.
        let col = anchor.1.min(head.1);
        let short = (a.min(h)..=a.max(h)).any(|l| self.line_len(l) < col);
        self.virtual_col = short.then_some(col);
        self.break_group = true;
    }

    // ── Selection ───────────────────────────────────────────────────────

    /// Put the caret at `at` (extending the selection), as the only one.
    pub fn set_caret(&mut self, at: usize, extend: bool) {
        self.extra.clear();
        self.place(at, extend);
    }

    /// [`Self::set_caret`] for the caret a command is working on.
    fn place(&mut self, at: usize, extend: bool) {
        self.catch_up();
        self.virtual_col = None;
        let at = at.min(self.len_chars());
        self.sel = if extend {
            Selection {
                anchor: self.sel.anchor,
                head: at,
            }
        } else {
            Selection::caret(at)
        };
        self.goal_col = None;
        self.break_group = true;
    }

    pub fn select_all(&mut self) {
        self.catch_up();
        self.extra.clear();
        self.sel = Selection {
            anchor: 0,
            head: self.len_chars(),
        };
        self.break_group = true;
    }

    /// Select the word (or run of punctuation/space) around `at`.
    pub fn select_word(&mut self, at: usize) {
        self.catch_up();
        self.extra.clear();
        let (start, end) = self.word_bounds(at);
        self.sel = Selection {
            anchor: start,
            head: end,
        };
        self.break_group = true;
    }

    pub fn select_line(&mut self, line: usize) {
        self.catch_up();
        self.extra.clear();
        let start = self.rope().line_to_char(line);
        let end = if line + 1 < self.line_count() {
            self.rope().line_to_char(line + 1)
        } else {
            self.len_chars()
        };
        self.sel = Selection {
            anchor: start,
            head: end,
        };
        self.break_group = true;
    }

    /// The word at char `at` (chars; empty off a word): Extend
    /// Selection's first step (D-251).
    pub fn word_range(&self, at: usize) -> Range<usize> {
        let (a, b) = self.word_bounds(at);
        a..b
    }

    /// Select the CamelHumps part of the word around `at` (S23: a
    /// double-click with Honor CamelHumps on); off a word, as
    /// `select_word`.
    pub fn select_hump(&mut self, at: usize) {
        self.catch_up();
        self.extra.clear();
        let (start, end) = self.word_bounds(at);
        let base = self.rope().line_to_char(self.char_to_line_col(start).0);
        let line = self.char_to_line_col(start).0;
        let chars: Vec<char> = self.line(line).chars().collect();
        let (s, e) = (start - base, end - base);
        let (mut a, mut b) = (s, e);
        if chars.get(s).is_some_and(|c| class(*c) == CharClass::Word) {
            let col = (at.min(end.saturating_sub(1)) - base).max(s);
            a = (s + 1..=col)
                .rev()
                .find(|&i| hump_stop(&chars, i))
                .unwrap_or(s);
            b = (col + 1..e).find(|&i| hump_stop(&chars, i)).unwrap_or(e);
        }
        self.sel = Selection {
            anchor: base + a,
            head: base + b,
        };
        self.break_group = true;
    }

    fn word_bounds(&self, at: usize) -> (usize, usize) {
        let (line, col) = self.char_to_line_col(at.min(self.len_chars()));
        let chars: Vec<char> = self.line(line).chars().collect();
        if chars.is_empty() {
            return (at, at);
        }
        let col = col.min(chars.len() - 1);
        let c = class(chars[col]);
        let mut s = col;
        while s > 0 && class(chars[s - 1]) == c {
            s -= 1;
        }
        let mut e = col;
        while e < chars.len() && class(chars[e]) == c {
            e += 1;
        }
        let base = self.rope().line_to_char(line);
        (base + s, base + e)
    }

    /// Move every caret.
    pub fn move_caret(&mut self, motion: Motion, extend: bool) {
        // Virtual space (S23): one caret, not selecting.
        let lone = self.virtual_space && !extend && self.extra.is_empty() && self.sel.is_empty();
        if lone && self.move_virtual(motion) {
            return;
        }
        let vc = self.virtual_col;
        let vertical = matches!(
            motion,
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_)
        );
        // Up or down from virtual space: that column's the goal.
        if lone
            && vertical
            && let Some(v) = vc
        {
            self.goal_col = Some(v);
        }
        self.each_caret(|b, _| b.move_one(motion, extend));
        if lone && vertical {
            self.stand_at_goal();
        }
    }

    /// → and ← in virtual space (S23): past the line's end and back.
    /// Whether it moved there.
    fn move_virtual(&mut self, motion: Motion) -> bool {
        self.catch_up();
        let (line, col) = self.char_to_line_col(self.sel.head);
        let len = self.line_len(line);
        match motion {
            Motion::Right if col == len => {
                let v = self.virtual_col.unwrap_or(len) + 1;
                self.virtual_col = Some(v);
                self.goal_col = None;
                self.break_group = true;
                true
            }
            Motion::Left if self.virtual_col.is_some_and(|v| v > len) && col == len => {
                let v = self.virtual_col.unwrap_or(len) - 1;
                self.virtual_col = (v > len).then_some(v);
                self.break_group = true;
                true
            }
            _ => false,
        }
    }

    /// After a vertical move: on a line too short for the goal column,
    /// the caret stands at that column past its end.
    fn stand_at_goal(&mut self) {
        let Some(goal) = self.goal_col else {
            return;
        };
        let (line, col) = self.char_to_line_col(self.sel.head);
        let len = self.line_len(line);
        if col == len && goal > len && self.folded.wrap().is_none() {
            self.virtual_col = Some(goal);
        }
    }

    /// A click at `col` of the caret's line (S23): past its end, the caret
    /// stands there (with virtual space on).
    pub fn place_virtual(&mut self, col: usize) {
        if !self.virtual_space || !self.extra.is_empty() || !self.sel.is_empty() {
            return;
        }
        let (line, at) = self.char_to_line_col(self.sel.head);
        let len = self.line_len(line);
        if at == len && col > len {
            self.virtual_col = Some(col);
            self.goal_col = Some(col);
        }
    }

    fn move_one(&mut self, motion: Motion, extend: bool) {
        self.catch_up();
        // Without shift, Left/Right collapse a selection to its edge.
        if !extend && !self.sel.is_empty() && matches!(motion, Motion::Left | Motion::Right) {
            let r = self.sel.range();
            let at = if motion == Motion::Left {
                r.start
            } else {
                r.end
            };
            self.place(at, false);
            return;
        }
        let head = self.sel.head;
        let (line, col) = self.char_to_line_col(head);
        // By rows shown: lines in folds are skipped (D-212); with soft
        // wrap, a line's own rows, keeping the column within the row
        // (D-217).
        let len = self.line_len(line);
        let (sub, vcol) = match self.folded.wrap() {
            Some(w) => {
                let sub = w.sub_of(line, col);
                let (start, _) = w.segment(line, sub, len);
                let indent = if sub > 0 { w.indent(line) } else { 0 };
                (sub, col - start.min(col) + indent)
            }
            None => (0, col),
        };
        let row = self.folded.row(line) as isize + sub as isize;
        let vertical = |this: &mut Self, target: isize| {
            let goal = *this.goal_col.get_or_insert(vcol);
            let last = this.folded.rows(this.line_count()) as isize - 1;
            if target < 0 {
                return 0;
            }
            if target > last {
                return this.len_chars();
            }
            // Over hint rows (D-481): no caret stops there, so on past them
            // the way it was going.
            let mut target = target;
            if let Some((_, k, above)) = this.folded.hint_at(target as usize) {
                target = if target > row {
                    target + (above - k) as isize
                } else {
                    target - (k as isize + 1)
                };
                if target < 0 {
                    return 0;
                }
            }
            let (mut line, mut sub) = this.folded.locate(target as usize);
            // Past a rendered doc comment, the way it was going (D-215).
            if let Some((a, b)) = this.folded.opaque(line) {
                let down = target > row;
                let to = if down && b + 1 < this.line_count() {
                    this.folded.row(b + 1)
                } else if !down && a > 0 {
                    this.folded.row(a) - 1
                } else {
                    return head;
                };
                (line, sub) = this.folded.locate(to);
            }
            match this.folded.wrap() {
                Some(w) => {
                    let len = this.line_len(line);
                    let (start, end) = w.segment(line, sub, len);
                    let indent = if sub > 0 { w.indent(line) } else { 0 };
                    let c = start + goal.saturating_sub(indent);
                    // Not past its row (its end is the next row's start).
                    let c = if sub == w.breaks(line).len() {
                        c.min(end)
                    } else {
                        c.min(end.saturating_sub(1)).max(start)
                    };
                    this.rope().line_to_char(line) + c
                }
                None => this.line_col_to_char(line, goal),
            }
        };
        // A CamelHumps stop going right: there, no spaces skipped.
        let mut hump_right: Option<usize> = None;
        let new = match motion {
            Motion::Left => head.saturating_sub(1),
            Motion::Right => (head + 1).min(self.len_chars()),
            Motion::Up => vertical(self, row - 1),
            Motion::Down => vertical(self, row + 1),
            Motion::PageUp(n) => vertical(self, row - n as isize),
            Motion::PageDown(n) => vertical(self, row + n as isize),
            // A wrapped line's later row: its start (D-354; macOS's and
            // IntelliJ's ⌘← and Home in soft-wrapped text).
            Motion::LineStart if sub > 0 => {
                let w = self.folded.wrap().expect("a wrapped line");
                let (start, _) = w.segment(line, sub, len);
                self.rope().line_to_char(line) + start
            }
            Motion::LineStart => {
                // Smart home: first non-space, then column 0.
                let text = self.line(line);
                let indent = text.chars().take_while(|c| *c == ' ' || *c == '\t').count();
                let target = if col == indent { 0 } else { indent };
                self.rope().line_to_char(line) + target
            }
            // A wrapped line's row but its last: its end (before the next
            // row's start, as vertical moves keep it).
            Motion::LineEnd
                if self
                    .folded
                    .wrap()
                    .is_some_and(|w| sub < w.breaks(line).len()) =>
            {
                let w = self.folded.wrap().expect("a wrapped line");
                let (start, end) = w.segment(line, sub, len);
                self.rope().line_to_char(line) + end.saturating_sub(1).max(start)
            }
            Motion::LineEnd => self.rope().line_to_char(line) + self.line_len(line),
            Motion::DocStart => 0,
            Motion::DocEnd => self.len_chars(),
            Motion::WordLeft => {
                let rope = self.rope();
                let mut at = head;
                // Skip spaces, then one run of the same class.
                while at > 0 && class(rope.char(at - 1)) == CharClass::Space {
                    at -= 1;
                }
                if at > 0 {
                    let end = at;
                    let c = class(rope.char(at - 1));
                    while at > 0 && class(rope.char(at - 1)) == c {
                        at -= 1;
                    }
                    // CamelHumps: only back to the hump before (S23).
                    if self.camel_humps && c == CharClass::Word {
                        let chars: Vec<char> = rope.slice(at..end).chars().collect();
                        if let Some(i) = (1..chars.len()).rev().find(|&i| hump_stop(&chars, i)) {
                            at += i;
                        }
                    }
                }
                at
            }
            Motion::WordRight => {
                let rope = self.rope();
                let n = rope.len_chars();
                let mut at = head;
                if at < n {
                    let c = class(rope.char(at));
                    while at < n && class(rope.char(at)) == c {
                        at += 1;
                    }
                    // CamelHumps: only on to the next hump (S23).
                    if self.camel_humps && c == CharClass::Word {
                        let chars: Vec<char> = rope.slice(head..at).chars().collect();
                        if let Some(i) = (1..chars.len()).find(|&i| hump_stop(&chars, i)) {
                            hump_right = Some(head + i);
                        }
                    }
                }
                match hump_right {
                    Some(h) => h,
                    None => {
                        while at < n
                            && class(rope.char(at)) == CharClass::Space
                            && rope.char(at) != '\n'
                        {
                            at += 1;
                        }
                        at
                    }
                }
            }
        };
        // Into a fold sideways: across it, to the end of its first line
        // going back, past its last going on.
        let new = match self
            .folded
            .hidden(self.rope().char_to_line(new.min(self.len_chars())))
        {
            Some((a, _)) if new < head => self.rope().line_to_char(a - 1) + self.line_len(a - 1),
            Some((_, b)) if b + 1 < self.line_count() => self.rope().line_to_char(b + 1),
            Some(_) => self.len_chars(),
            None => new,
        };
        // A rendered doc comment: across all of it (D-215).
        let new_line = self.rope().char_to_line(new.min(self.len_chars()));
        let new = match self.folded.opaque(new_line) {
            Some((a, _)) if new < head && a > 0 => {
                self.rope().line_to_char(a - 1) + self.line_len(a - 1)
            }
            Some((_, b)) if new >= head && b + 1 < self.line_count() => {
                self.rope().line_to_char(b + 1)
            }
            Some(_) => head,
            None => new,
        };
        let keep_goal = matches!(
            motion,
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_)
        );
        let goal = self.goal_col;
        self.place(new, extend);
        if keep_goal {
            self.goal_col = goal;
        }
    }

    // ── Editing ─────────────────────────────────────────────────────────

    /// Replace `range` with `text`, recording undo. Leaves the caret after
    /// the inserted text.
    fn replace(&mut self, range: Range<usize>, text: &str, kind: EditKind) {
        let before = self.sel;
        let removed = self.rope().slice(range.clone()).to_string();
        self.splice(range.clone(), text);
        let after = Selection::caret(range.start + text.chars().count());
        self.sel = after;
        self.goal_col = None;
        let break_group = self.break_group;
        let mut d = self.doc.borrow_mut();
        d.version += 1;
        d.redo.clear();
        let edit = Edit {
            at: range.start,
            removed,
            inserted: text.to_string(),
        };
        let now = Instant::now();
        // A command at several carets: one undo step (its first edit made
        // or extended it; `each_caret` sets the carets after).
        if let Some((_, true)) = &self.multi
            && let Some(g) = d.undo.last_mut()
        {
            g.edits.push(edit);
            g.last = now;
        } else {
            let before = match &self.multi {
                Some((all, _)) => all.clone(),
                None => vec![before],
            };
            let merge = !break_group
                && kind != EditKind::Other
                && !text.contains('\n')
                && d.undo.last().is_some_and(|g| {
                    g.kind == kind && now.duration_since(g.last) < MERGE_WINDOW && g.after == before
                });
            if merge {
                let g = d.undo.last_mut().unwrap();
                g.edits.push(edit);
                g.after = vec![after];
                g.last = now;
            } else {
                d.undo.push(UndoGroup {
                    edits: vec![edit],
                    before,
                    after: vec![after],
                    kind,
                    last: now,
                });
            }
            if let Some((_, join)) = &mut self.multi {
                *join = true;
            }
        }
        d.typed = kind == EditKind::Delete;
        self.break_group = text.contains('\n');
    }

    /// Type `text` over the selection.
    pub fn insert(&mut self, text: &str) {
        // Carets in virtual space get spaces up to their column first.
        let column = self.virtual_col;
        self.each_caret(|b, _| {
            if let Some(col) = column
                && b.sel.is_empty()
            {
                let (line, at) = b.char_to_line_col(b.sel.head);
                if at == b.line_len(line) && at < col {
                    b.insert_one(&format!("{}{text}", " ".repeat(col - at)));
                    return;
                }
            }
            b.insert_one(text);
        });
    }

    /// Type one keystroke's `text` at each caret, pairing brackets and
    /// quotes (D-583): what the keyboard types, where [`Buffer::insert`]
    /// is text put in as it is.
    pub fn type_text(&mut self, text: &str) {
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            self.insert(text);
            return;
        };
        let pairs = self.pairs();
        let hook = self.doc.borrow().typed_hook.clone();
        if (pairs.is_empty() && hook.is_none() && !self.has_key_hook())
            || self.virtual_col.is_some()
        {
            self.insert(text);
            return;
        }
        self.each_caret(|b, _| b.type_one(c, &pairs, hook.as_ref()));
    }

    fn type_one(&mut self, c: char, pairs: &Pairs, hook: Option<&TypedHook>) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        if self.hook_key(Key::Char(c)) {
            return;
        }
        let range = self.sel.range();
        if self.sel.is_empty()
            && let Some(hook) = hook
        {
            let typed = hook(&self.rope(), range.start, c);
            if let Some(mut t) = typed {
                // Back to front, so each range is still where it was.
                t.edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
                for (r, text) in &t.edits {
                    self.replace(r.clone(), text, EditKind::Typing);
                }
                self.doc.borrow_mut().typed = true;
                self.land(Selection::caret(t.caret.min(self.len_chars())));
                return;
            }
        }
        let (prev, next) = {
            let rope = self.rope();
            let prev = (range.start > 0).then(|| rope.char(range.start - 1));
            let next = (range.end < rope.len_chars()).then(|| rope.char(range.end));
            (prev, next)
        };
        let closer = pairs.closer(c);
        let quote = pairs.quotes.contains(&c);
        if !self.sel.is_empty() {
            match closer {
                Some(close) if pairs.surround => {
                    let inner = self.rope().slice(range.clone()).to_string();
                    let n = inner.chars().count();
                    let forward = self.sel.head >= self.sel.anchor;
                    self.replace(
                        range.clone(),
                        &format!("{c}{inner}{close}"),
                        EditKind::Other,
                    );
                    let (a, h) = (range.start + 1, range.start + 1 + n);
                    let sel = if forward {
                        Selection { anchor: a, head: h }
                    } else {
                        Selection { anchor: h, head: a }
                    };
                    self.land(sel);
                }
                _ => self.insert_one(&c.to_string()),
            }
            return;
        }
        let at = range.start;
        let (line, col) = self.char_to_line_col(at);
        let text = self.line(line);
        let in_string = quote && in_quotes(&text, col, c);
        // A closer (or a string's closing quote) over the same one: step
        // past it.
        if next == Some(c) && (pairs.is_closer(c) || in_string) {
            self.land(Selection::caret(at + 1));
            return;
        }
        let free_after = next.is_none_or(|n| {
            n.is_whitespace() || pairs.is_closer(n) || matches!(n, ',' | ';' | ':')
        });
        let free_before = !quote
            || prev.is_none_or(|p| !(p.is_alphanumeric() || p == '_' || p == '\\' || p == c));
        match closer {
            Some(close) if free_after && free_before && !in_string => {
                self.replace(at..at, &format!("{c}{close}"), EditKind::Typing);
                self.doc.borrow_mut().typed = true;
                self.land(Selection::caret(at + 1));
            }
            _ => self.insert_one(&c.to_string()),
        }
    }

    /// Put the selection at `sel` after an edit at this caret, keeping the
    /// undo step's "after" (so typing on joins it).
    fn land(&mut self, sel: Selection) {
        let old = self.sel;
        self.sel = sel;
        self.goal_col = None;
        if self.multi.is_none()
            && let Some(g) = self.doc.borrow_mut().undo.last_mut()
            && g.after == [old]
        {
            g.after = vec![sel];
        }
    }

    /// The column carets past their line's end stand at (column
    /// selection), if any.
    pub fn virtual_col(&self) -> Option<usize> {
        self.virtual_col
    }

    fn insert_one(&mut self, text: &str) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        let kind = if self.sel.is_empty() {
            EditKind::Typing
        } else {
            EditKind::Other
        };
        self.replace(self.sel.range(), text, kind);
        self.doc.borrow_mut().typed = true;
    }

    /// Paste: like insert, but always its own undo step.
    /// With several carets and as many lines as carets, a line at each
    /// (IntelliJ's); otherwise all of it at each.
    pub fn paste(&mut self, text: &str) {
        let lines: Vec<&str> = text
            .strip_suffix('\n')
            .unwrap_or(text)
            .split('\n')
            .collect();
        if !self.extra.is_empty() && lines.len() == self.extra.len() + 1 {
            self.each_caret(|b, k| b.paste_one(lines[k]));
        } else {
            self.each_caret(|b, _| b.paste_one(text));
        }
    }

    fn paste_one(&mut self, text: &str) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        self.replace(self.sel.range(), text, EditKind::Other);
        self.break_group = true;
    }

    /// Enter: newline plus the current line's indent, one level deeper
    /// after an opening brace.
    pub fn newline(&mut self) {
        self.each_caret(|b, _| b.newline_one());
    }

    fn newline_one(&mut self) {
        self.catch_up();
        if self.read_only() || self.hook_key(Key::Enter) {
            return;
        }
        let (line, col) = self.char_to_line_col(self.sel.range().start);
        let text = self.line(line);
        let indent: String = text
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let before: String = text.chars().take(col).collect();
        let end = self.sel.range().end;
        let (_, end_col) = self.char_to_line_col(end);
        let after: String = self.line(line).chars().skip(end_col.max(col)).collect();
        // Between a pair (`{|}`): the closer on its own line (D-583).
        let pairs = self.pairs();
        let brackets = if pairs.brackets.is_empty() {
            vec![('{', '}')]
        } else {
            pairs.brackets
        };
        let (b, a) = (before.trim_end(), after.trim_start());
        if self.char_to_line_col(end).0 == line
            && brackets
                .iter()
                .any(|(o, c)| b.ends_with(*o) && a.starts_with(*c))
        {
            let unit = self.format().indent.unit();
            let start = self.sel.range().start;
            self.replace(
                self.sel.range(),
                &format!("\n{indent}{unit}\n{indent}"),
                EditKind::Other,
            );
            let caret = start + 1 + indent.chars().count() + unit.chars().count();
            self.land(Selection::caret(caret));
            return;
        }
        let extra = if b.ends_with('{') {
            self.format().indent.unit()
        } else {
            String::new()
        };
        self.replace(
            self.sel.range(),
            &format!("\n{indent}{extra}"),
            EditKind::Other,
        );
    }

    /// Tab: indent to the next tab stop.
    pub fn tab(&mut self) {
        self.each_caret(|b, _| b.tab_one());
    }

    fn tab_one(&mut self) {
        self.catch_up();
        if self.read_only() || self.hook_key(Key::Tab) {
            return;
        }
        let indent = self.format().indent;
        if indent.tabs {
            self.replace(self.sel.range(), "\t", EditKind::Other);
            return;
        }
        let (_, col) = self.char_to_line_col(self.sel.range().start);
        let n = indent.width - col % indent.width;
        self.replace(self.sel.range(), &" ".repeat(n), EditKind::Other);
    }

    pub fn backspace(&mut self) {
        // In virtual space (S23): a step back, nothing deleted.
        if self.virtual_space && self.extra.is_empty() && self.sel.is_empty() {
            let (line, col) = self.char_to_line_col(self.sel.head);
            let len = self.line_len(line);
            if col == len
                && let Some(v) = self.virtual_col.filter(|v| *v > len)
            {
                self.virtual_col = (v - 1 > len).then_some(v - 1);
                return;
            }
        }
        self.each_caret(|b, _| b.backspace_one());
    }

    fn backspace_one(&mut self) {
        self.catch_up();
        if self.read_only() || self.hook_key(Key::Backspace) {
            return;
        }
        if !self.sel.is_empty() {
            self.replace(self.sel.range(), "", EditKind::Other);
            return;
        }
        let at = self.sel.head;
        if at == 0 {
            return;
        }
        // In an empty pair, both (D-583).
        let pairs = self.pairs();
        if !pairs.is_empty() && at < self.len_chars() {
            let (p, n) = {
                let rope = self.rope();
                (rope.char(at - 1), rope.char(at))
            };
            // A quote only where it opens the string (not `"a"|"b"`).
            let opens = !pairs.quotes.contains(&p) || {
                let (line, col) = self.char_to_line_col(at - 1);
                !in_quotes(&self.line(line), col, p)
            };
            if pairs.closer(p) == Some(n) && opens {
                self.replace(at - 1..at + 1, "", EditKind::Delete);
                return;
            }
        }
        // In leading whitespace, delete back to the previous tab stop.
        let (line, col) = self.char_to_line_col(at);
        let prefix: String = self.line(line).chars().take(col).collect();
        let width = self.format().indent.width.max(1);
        let start = if col > 0 && prefix.chars().all(|c| c == ' ') {
            at - ((col - 1) % width + 1)
        } else {
            at - 1
        };
        self.replace(start..at, "", EditKind::Delete);
    }

    pub fn delete_forward(&mut self) {
        self.each_caret(|b, _| b.delete_forward_one());
    }

    fn delete_forward_one(&mut self) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        if !self.sel.is_empty() {
            self.replace(self.sel.range(), "", EditKind::Other);
        } else if self.sel.head < self.len_chars() {
            self.replace(self.sel.head..self.sel.head + 1, "", EditKind::Delete);
        }
    }

    /// Delete from the caret back to the previous word boundary.
    pub fn delete_word_left(&mut self) {
        self.each_caret(|b, _| b.delete_word_left_one());
    }

    /// Delete from the caret on to the next word boundary (Delete to Word
    /// End).
    pub fn delete_word_right(&mut self) {
        self.each_caret(|b, _| b.delete_word_right_one());
    }

    fn delete_word_right_one(&mut self) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        if self.sel.is_empty() {
            let start = self.sel.head;
            self.move_one(Motion::WordRight, true);
            self.sel.anchor = start;
        }
        self.replace(self.sel.range(), "", EditKind::Other);
    }

    fn delete_word_left_one(&mut self) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        if self.sel.is_empty() {
            let end = self.sel.head;
            self.move_one(Motion::WordLeft, true);
            self.sel.anchor = end;
        }
        self.replace(self.sel.range(), "", EditKind::Other);
    }

    /// Delete the lines the selection touches (JetBrains: Cmd+Backspace).
    pub fn delete_lines(&mut self) {
        self.each_caret(|b, _| b.delete_lines_one());
    }

    fn delete_lines_one(&mut self) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        let r = self.sel.range();
        let (first, last) = (
            self.rope().char_to_line(r.start),
            self.rope().char_to_line(r.end),
        );
        let start = self.rope().line_to_char(first);
        let end = if last + 1 < self.line_count() {
            self.rope().line_to_char(last + 1)
        } else {
            self.len_chars()
        };
        // Deleting the final line also removes the newline before it.
        let start = if end == self.len_chars() && start > 0 {
            start - 1
        } else {
            start
        };
        self.replace(start..end, "", EditKind::Other);
        let line = self
            .rope()
            .char_to_line(self.sel.head.min(self.len_chars()));
        self.place(self.line_col_to_char(line, 0), false);
    }

    /// The lines the selection covers (first, last); a selection ending
    /// at a line's start doesn't take that line.
    fn sel_lines(&self) -> (usize, usize) {
        let r = self.sel.range();
        let rope = self.rope();
        let first = rope.char_to_line(r.start);
        let mut last = rope.char_to_line(r.end);
        if last > first && r.end == rope.line_to_char(last) {
            last -= 1;
        }
        (first, last)
    }

    /// The lines the primary selection covers, (first, last); one ending
    /// at a line's start doesn't take that line.
    pub fn selection_lines(&self) -> (usize, usize) {
        self.sel_lines()
    }

    /// From the start of line `first` to the end of line `last`, without
    /// its line ending.
    fn lines_span(&self, first: usize, last: usize) -> Range<usize> {
        self.rope().line_to_char(first)..self.rope().line_to_char(last) + self.line_len(last)
    }

    /// Whether `line` is the empty line after a final newline (not a line
    /// to move or join with).
    fn is_end_line(&self, line: usize) -> bool {
        line + 1 == self.line_count() && line > 0 && self.line_len(line) == 0
    }

    /// Replace lines `first..=last` with `lines`, as one step, the
    /// selection going to `sel` (in the text after).
    fn replace_lines(&mut self, first: usize, last: usize, lines: &[String], sel: Selection) {
        let span = self.lines_span(first, last);
        self.replace(span, &lines.join("\n"), EditKind::Other);
        let len = self.len_chars();
        self.sel = Selection {
            anchor: sel.anchor.min(len),
            head: sel.head.min(len),
        };
    }

    /// Move the selection's lines (or the caret's) up or down past the
    /// next line, carets with them (IntelliJ's Move Line Up/Down, ⇧⌥↑/↓;
    /// D-251).
    pub fn move_lines(&mut self, down: bool) {
        self.each_caret(|b, _| b.move_lines_one(down));
    }

    fn move_lines_one(&mut self, down: bool) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        let (first, last) = self.sel_lines();
        let (a, b) = if down {
            if last + 1 >= self.line_count() || self.is_end_line(last + 1) {
                return;
            }
            (first, last + 1)
        } else {
            if first == 0 {
                return;
            }
            (first - 1, last)
        };
        let mut lines: Vec<String> = (a..=b).map(|l| self.line(l)).collect();
        let shift = if down {
            let next = lines.pop().unwrap();
            let n = next.chars().count() as isize + 1;
            lines.insert(0, next);
            n
        } else {
            let prev = lines.remove(0);
            let n = prev.chars().count() as isize + 1;
            lines.push(prev);
            -n
        };
        let by = |c: usize| (c as isize + shift).max(0) as usize;
        let sel = Selection {
            anchor: by(self.sel.anchor),
            head: by(self.sel.head),
        };
        self.replace_lines(a, b, &lines, sel);
    }

    /// Swap two blocks of whole lines (inclusive ranges, `upper` before
    /// `lower`), the lines between staying put; the caret moves with its
    /// block. One undo step (Move Statement, D-251).
    pub fn swap_line_blocks(
        &mut self,
        upper: std::ops::RangeInclusive<usize>,
        lower: std::ops::RangeInclusive<usize>,
    ) {
        self.catch_up();
        if self.read_only() || upper.end() >= lower.start() {
            return;
        }
        self.extra.clear();
        let text = |b: &Self, r: std::ops::RangeInclusive<usize>| {
            r.map(|l| b.line(l)).collect::<Vec<_>>().join("\n")
        };
        let u = text(self, upper.clone());
        let l = text(self, lower.clone());
        let gap: Vec<String> = (upper.end() + 1..*lower.start())
            .map(|g| self.line(g))
            .collect();
        let mid = if gap.is_empty() {
            "\n".to_string()
        } else {
            format!("\n{}\n", gap.join("\n"))
        };
        let (ul, ml, ll) = (u.chars().count(), mid.chars().count(), l.chars().count());
        let start = self.rope().line_to_char(*upper.start());
        let at = |c: usize| -> usize {
            let rel = c.saturating_sub(start);
            if c < start || rel > ul + ml + ll {
                c
            } else if rel <= ul {
                start + ll + ml + rel
            } else if rel >= ul + ml {
                start + rel - ul - ml
            } else {
                start + ll + (rel - ul)
            }
        };
        let sel = Selection {
            anchor: at(self.sel.anchor),
            head: at(self.sel.head),
        };
        let lines = vec![format!("{l}{mid}{u}")];
        self.replace_lines(*upper.start(), *lower.end(), &lines, sel);
    }

    /// Join the selection's lines, or the caret's line with the next
    /// (IntelliJ's Join Lines, ⌃⇧J; D-251): each next line's indent and
    /// the line ending become one space (none around brackets and before
    /// `.`, `,`, `;`), and a next line's `line_comment` prefix goes when
    /// the line before is a comment too.
    pub fn join_lines(&mut self, line_comment: Option<&str>) {
        self.each_caret(|b, _| b.join_lines_one(line_comment));
    }

    fn join_lines_one(&mut self, line_comment: Option<&str>) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        let (first, mut last) = self.sel_lines();
        if last == first {
            last = first + 1;
        }
        if last >= self.line_count() || self.is_end_line(last) {
            return;
        }
        let mut joined = self.line(first);
        let mut join_at = None;
        for l in first + 1..=last {
            let next = self.line(l);
            let mut next = next.trim_start();
            let is_comment = |t: &str| line_comment.is_some_and(|c| t.trim_start().starts_with(c));
            if is_comment(&joined)
                && let Some(c) = line_comment
                && let Some(rest) = next.strip_prefix(c)
            {
                next = rest.trim_start();
            }
            joined.truncate(joined.trim_end().len());
            if join_at.is_none() {
                join_at = Some(joined.chars().count());
            }
            let tight = joined.ends_with(['(', '['])
                || next.starts_with([')', ']', '.', ',', ';'])
                || next.is_empty()
                || joined.is_empty();
            if !tight {
                joined.push(' ');
            }
            joined.push_str(next);
        }
        let caret = self.rope().line_to_char(first) + join_at.unwrap_or(0);
        self.replace_lines(first, last, &[joined], Selection::caret(caret));
    }

    /// Toggle the selection's case, or the word's at the caret: upper case
    /// unless it has no lower case letters, then lower (IntelliJ's Toggle
    /// Case, ⇧⌘U; D-251). The selection stays on the text.
    pub fn toggle_case(&mut self) {
        self.each_caret(|b, _| b.toggle_case_one());
    }

    fn toggle_case_one(&mut self) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        let had = !self.sel.is_empty();
        let r = if had {
            self.sel.range()
        } else {
            let (a, b) = self.word_bounds(self.sel.head);
            a..b
        };
        if r.is_empty() {
            return;
        }
        let text = self.rope().slice(r.clone()).to_string();
        let new = if text.chars().any(char::is_lowercase) {
            text.to_uppercase()
        } else {
            text.to_lowercase()
        };
        if new == text {
            return;
        }
        let caret = self.sel;
        let n = new.chars().count();
        self.replace(r.clone(), &new, EditKind::Other);
        self.sel = if had {
            if caret.anchor <= caret.head {
                Selection {
                    anchor: r.start,
                    head: r.start + n,
                }
            } else {
                Selection {
                    anchor: r.start + n,
                    head: r.start,
                }
            }
        } else {
            Selection::caret(caret.head.min(r.start + n))
        };
    }

    /// Transpose (IntelliJ's): swap the characters either side of each
    /// caret and move past them; at a line's end, its last two (S19).
    pub fn transpose(&mut self) {
        self.each_caret(|b, _| b.transpose_one());
    }

    fn transpose_one(&mut self) {
        self.catch_up();
        if self.read_only() || !self.sel.is_empty() {
            return;
        }
        let at = self.sel.head;
        let (line, col) = self.char_to_line_col(at);
        let len = self.line_len(line);
        if col == 0 || len < 2 {
            return;
        }
        let (from, caret) = if col >= len {
            (at - 2, at)
        } else {
            (at - 1, at + 1)
        };
        let pair: String = {
            let two: Vec<char> = self.rope().slice(from..from + 2).chars().collect();
            two.into_iter().rev().collect()
        };
        self.replace(from..from + 2, &pair, EditKind::Other);
        self.sel = Selection::caret(caret);
    }

    /// The lines Sort Lines and Reverse Lines work on: the selection's,
    /// else the whole text's (less a last empty line). Whether there was
    /// a selection.
    fn lines_to_order(&self) -> (usize, usize, bool) {
        if !self.sel.is_empty() {
            let (a, b) = self.sel_lines();
            return (a, b, true);
        }
        let mut last = self.line_count().saturating_sub(1);
        if self.is_end_line(last) {
            last -= 1;
        }
        (0, last, false)
    }

    /// Sort Lines, or Reverse Lines (`reverse`; IntelliJ's, S19): the
    /// selection's lines, else the whole text's, as one step. The
    /// selection stays on them.
    pub fn order_lines(&mut self, reverse: bool) {
        self.catch_up();
        if self.read_only() || self.has_extra_carets() {
            return;
        }
        let (first, last, selected) = self.lines_to_order();
        if last <= first {
            return;
        }
        let mut lines: Vec<String> = (first..=last).map(|l| self.line(l)).collect();
        if reverse {
            lines.reverse();
        } else {
            lines.sort();
        }
        let before: Vec<String> = (first..=last).map(|l| self.line(l)).collect();
        if lines == before {
            return;
        }
        let start = self.rope().line_to_char(first);
        let end =
            start + lines.iter().map(|l| l.chars().count()).sum::<usize>() + (lines.len() - 1);
        let sel = if selected {
            Selection {
                anchor: start,
                head: end,
            }
        } else {
            self.sel
        };
        self.replace_lines(first, last, &lines, sel);
    }

    /// Move Caret to Next or Previous Paragraph (IntelliJ's, S19): to the
    /// blank line after (or before) the paragraph the caret is in or
    /// next to; the text's end or start if there's none. `extend` keeps
    /// the anchor (with Selection).
    pub fn paragraph_move(&mut self, forward: bool, extend: bool) {
        self.catch_up();
        let blank = |b: &Self, l: usize| b.line(l).trim().is_empty();
        let n = self.line_count();
        let mut l = self.char_to_line_col(self.sel.head).0;
        let to = if forward {
            while l + 1 < n && blank(self, l + 1) {
                l += 1;
            }
            l += 1;
            while l < n && !blank(self, l) {
                l += 1;
            }
            if l >= n {
                self.len_chars()
            } else {
                self.rope().line_to_char(l)
            }
        } else {
            while l > 0 && blank(self, l - 1) {
                l -= 1;
            }
            let mut k = l;
            while k > 0 && !blank(self, k - 1) {
                k -= 1;
            }
            if k == 0 {
                0
            } else {
                self.rope().line_to_char(k - 1)
            }
        };
        let anchor = if extend { self.sel.anchor } else { to };
        self.sel = Selection { anchor, head: to };
        self.goal_col = None;
        self.break_group = true;
    }

    /// Next Occurrence of the Word at Caret (IntelliJ's, S19): the next
    /// match of the selection's text, else of the word at the caret
    /// (whole words), wrapping round, selected. False if there's none.
    pub fn find_word_at_caret(&mut self) -> bool {
        self.catch_up();
        let r = if self.sel.is_empty() {
            let (a, b) = self.word_bounds(self.sel.head);
            if a == b {
                return false;
            }
            a..b
        } else {
            self.sel.range()
        };
        let found = self.occurrences(r.clone());
        let Some(m) = found
            .iter()
            .find(|m| m.start >= r.end)
            .or_else(|| found.iter().find(|m| **m != r))
            .cloned()
        else {
            return false;
        };
        self.clear_extra_carets();
        self.sel = Selection {
            anchor: m.start,
            head: m.end,
        };
        self.break_group = true;
        true
    }

    /// Find Next after Add Next Occurrence (IntelliJ's skip, S19): the
    /// newest occurrence moves on to the next one not yet selected. False
    /// without extra carets or a next one.
    pub fn skip_occurrence(&mut self) -> bool {
        self.catch_up();
        if self.extra.is_empty() || self.sel.is_empty() {
            return false;
        }
        let r = self.sel.range();
        let taken: Vec<Range<usize>> = self.extra.iter().map(|(s, _)| s.range()).collect();
        let found = self.occurrences(r.clone());
        let Some(m) = found
            .iter()
            .filter(|m| m.start >= r.end)
            .chain(found.iter().filter(|m| m.start < r.start))
            .find(|m| !taken.contains(m))
            .cloned()
        else {
            return false;
        };
        self.sel = Selection {
            anchor: m.start,
            head: m.end,
        };
        self.break_group = true;
        true
    }

    /// Auto-Indent Lines (IntelliJ's ⌃⌥I, S19): each of the selection's
    /// lines (or the caret's) indented by the brackets the line above
    /// leaves open, one level less for a line starting with a closer, as
    /// Enter indents. Blank lines are left. One step.
    pub fn auto_indent_lines(&mut self) {
        self.catch_up();
        if self.read_only() || self.has_extra_carets() {
            return;
        }
        let (first, last) = self.sel_lines();
        let brackets = self.brackets();
        let indent = self.format().indent;
        let cols = |s: &str| -> usize {
            s.chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .map(|c| if c == '\t' { indent.width } else { 1 })
                .sum()
        };
        let make = |n: usize| -> String {
            if indent.tabs {
                "\t".repeat(n / indent.width.max(1)) + &" ".repeat(n % indent.width.max(1))
            } else {
                " ".repeat(n)
            }
        };
        // The line above the first that has text.
        let mut prev: Option<String> = (0..first)
            .rev()
            .map(|l| self.line(l))
            .find(|t| !t.trim().is_empty());
        let mut out = Vec::new();
        for l in first..=last {
            let text = self.line(l);
            let body = text.trim_start_matches([' ', '\t']);
            if body.is_empty() {
                out.push(text);
                continue;
            }
            let mut want = match &prev {
                Some(p) => {
                    let open = !smart::unclosed(p, &brackets).is_empty();
                    cols(p) + if open { indent.width } else { 0 }
                }
                None => 0,
            };
            if body
                .chars()
                .next()
                .is_some_and(|c| brackets.iter().any(|(_, close)| *close == c))
            {
                want = want.saturating_sub(indent.width);
            }
            let line = format!("{}{body}", make(want));
            prev = Some(line.clone());
            out.push(line);
        }
        let before: Vec<String> = (first..=last).map(|l| self.line(l)).collect();
        if out == before {
            return;
        }
        // The caret keeps its place in its line's text.
        let (cl, cc) = self.char_to_line_col(self.sel.head);
        let lead = |t: &str| t.chars().count() - t.trim_start_matches([' ', '\t']).chars().count();
        let had = !self.sel.is_empty();
        self.replace_lines(first, last, &out, Selection::caret(0));
        let start = self.rope().line_to_char(first);
        if had {
            let end_line = last;
            let end = self.rope().line_to_char(end_line) + self.line_len(end_line);
            self.sel = Selection {
                anchor: start,
                head: end,
            };
        } else if (first..=last).contains(&cl) {
            let (now, was) = (lead(&out[cl - first]), lead(&before[cl - first]));
            let col = if cc >= was { cc - was + now } else { now };
            self.sel = Selection::caret(self.line_col_to_char(cl, col.min(self.line_len(cl))));
        }
    }

    /// Comment the selection's lines (or the caret's) with `token`, or
    /// uncomment them if every non-blank one is commented (IntelliJ's
    /// Comment with Line Comment, ⌘/; D-251). The token goes at the
    /// lines' least indent, followed by a space. Without a selection the
    /// caret then moves down a line, as IntelliJ's.
    pub fn toggle_line_comment(&mut self, token: &str) {
        self.each_caret(|b, _| b.line_comment_one(token));
    }

    fn line_comment_one(&mut self, token: &str) {
        self.catch_up();
        if self.read_only() || token.is_empty() {
            return;
        }
        let (first, last) = self.sel_lines();
        let lines: Vec<String> = (first..=last).map(|l| self.line(l)).collect();
        let blank = |l: &String| l.trim().is_empty();
        let all_blank = lines.iter().all(blank);
        let counts = |l: &String| !blank(l) || all_blank;
        let commented = !all_blank
            && lines
                .iter()
                .filter(|l| counts(l))
                .all(|l| l.trim_start().starts_with(token));
        let new: Vec<String> = if commented {
            lines
                .iter()
                .map(|l| {
                    let indent = l.len() - l.trim_start().len();
                    match l[indent..].strip_prefix(token) {
                        Some(rest) => {
                            let rest = rest.strip_prefix(' ').unwrap_or(rest);
                            format!("{}{rest}", &l[..indent])
                        }
                        None => l.clone(),
                    }
                })
                .collect()
        } else {
            let indent = lines
                .iter()
                .filter(|l| counts(l))
                .map(|l| l.len() - l.trim_start().len())
                .min()
                .unwrap_or(0);
            lines
                .iter()
                .map(|l| {
                    if !counts(l) {
                        return l.clone();
                    }
                    let at = indent.min(l.len());
                    format!("{}{token} {}", &l[..at], &l[at..])
                })
                .collect()
        };
        let had = !self.sel.is_empty();
        let (line, col) = self.char_to_line_col(self.sel.head);
        self.replace_lines(first, last, &new, Selection::caret(0));
        let rope_line = |b: &Self, l: usize| b.rope().line_to_char(l);
        self.sel = if had {
            let end = rope_line(self, last) + self.line_len(last);
            Selection {
                anchor: rope_line(self, first),
                head: end,
            }
        } else if last + 1 < self.line_count() {
            let col = col.min(self.line_len(line + 1));
            Selection::caret(rope_line(self, line + 1) + col)
        } else {
            Selection::caret(rope_line(self, line) + col.min(self.line_len(line)))
        };
    }

    /// Wrap the selection in `open` and `close`, or unwrap it if it's one
    /// comment; without a selection, insert both with the caret between
    /// (IntelliJ's Comment with Block Comment, ⌥⌘/; D-251).
    pub fn toggle_block_comment(&mut self, open: &str, close: &str) {
        self.each_caret(|b, _| b.block_comment_one(open, close));
    }

    fn block_comment_one(&mut self, open: &str, close: &str) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        let r = self.sel.range();
        let (on, cn) = (open.chars().count(), close.chars().count());
        if r.is_empty() {
            self.replace(r.clone(), &format!("{open}{close}"), EditKind::Other);
            self.sel = Selection::caret(r.start + on);
            return;
        }
        let text = self.rope().slice(r.clone()).to_string();
        let n = text.chars().count();
        if n >= on + cn && text.starts_with(open) && text.ends_with(close) {
            let inner = &text[open.len()..text.len() - close.len()];
            self.replace(r.clone(), inner, EditKind::Other);
            self.sel = Selection {
                anchor: r.start,
                head: r.start + n - on - cn,
            };
        } else {
            self.replace(r.clone(), &format!("{open}{text}{close}"), EditKind::Other);
            self.sel = Selection {
                anchor: r.start,
                head: r.start + n + on + cn,
            };
        }
    }

    /// Duplicate the selection, or the caret's line (JetBrains: Cmd+D).
    pub fn duplicate(&mut self) {
        self.each_caret(|b, _| b.duplicate_one());
    }

    fn duplicate_one(&mut self) {
        self.catch_up();
        if self.read_only() {
            return;
        }
        if self.sel.is_empty() {
            let (line, col) = self.char_to_line_col(self.sel.head);
            let text = self.line(line);
            let end = self.rope().line_to_char(line) + self.line_len(line);
            self.replace(end..end, &format!("\n{text}"), EditKind::Other);
            let target = self.line_col_to_char(line + 1, col);
            self.place(target, false);
        } else {
            let r = self.sel.range();
            let text = self.selected_text();
            self.replace(r.end..r.end, &text, EditKind::Other);
            self.sel = Selection {
                anchor: r.end,
                head: r.end + text.chars().count(),
            };
        }
    }

    pub fn undo(&mut self) -> bool {
        self.catch_up();
        if self.read_only() {
            return false;
        }
        let Some(group) = self.doc.borrow_mut().undo.pop() else {
            return false;
        };
        for e in group.edits.iter().rev() {
            let end = e.at + e.inserted.chars().count();
            let removed = e.removed.clone();
            self.splice(e.at..end, &removed);
        }
        self.restore(&group.before);
        let mut d = self.doc.borrow_mut();
        d.redo.push(group);
        d.version += 1;
        self.break_group = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        self.catch_up();
        if self.read_only() {
            return false;
        }
        let Some(group) = self.doc.borrow_mut().redo.pop() else {
            return false;
        };
        for e in &group.edits {
            let end = e.at + e.removed.chars().count();
            let inserted = e.inserted.clone();
            self.splice(e.at..end, &inserted);
        }
        self.restore(&group.after);
        let mut d = self.doc.borrow_mut();
        d.undo.push(group);
        d.version += 1;
        self.break_group = true;
        true
    }
}

/// (line, UTF-16 column) of char index `at` in `rope`.
fn utf16_position(rope: &Rope, at: usize) -> (u32, u32) {
    let line = rope.char_to_line(at);
    let start = rope.line_to_char(line);
    let col: usize = rope.slice(start..at).chars().map(char::len_utf16).sum();
    (line as u32, col as u32)
}

/// `dirty` grown by an edit replacing `range` with `n` chars, mapped into
/// the text after it.
fn grow(dirty: Option<Range<usize>>, range: Range<usize>, n: usize) -> Range<usize> {
    let (s, e) = (range.start, range.end);
    let map = |p: usize| {
        if p <= s {
            p
        } else if p >= e {
            p - (e - s) + n
        } else {
            s + n
        }
    };
    match dirty {
        None => s..s + n,
        Some(d) => map(d.start).min(s)..map(d.end).max(s + n),
    }
}

#[cfg(test)]
mod tests {

    /// EditorConfig's final newline (S21): added, or every final break
    /// taken away; nothing when it's already so.
    #[test]
    fn final_newline_added_or_taken() {
        use super::*;
        let mut b = Buffer::new("a\nb");
        assert!(b.set_final_newline(true));
        assert_eq!(b.text(), "a\nb\n");
        assert!(!b.set_final_newline(true));
        let mut b = Buffer::new("a\n\n\n");
        assert!(b.set_final_newline(false));
        assert_eq!(b.text(), "a");
        assert!(!Buffer::new("").set_final_newline(true));
    }

    #[test]
    fn transpose_sort_paragraphs_words_and_indent() {
        use super::*;

        // Transpose: around the caret, then at a line's end.
        let mut b = Buffer::new("abc\n");
        b.set_caret(1, false);
        b.transpose();
        assert_eq!(b.text(), "bac\n");
        assert_eq!(b.caret(), 2);
        b.set_caret(3, false);
        b.transpose();
        assert_eq!(b.text(), "bca\n");
        // Sort and reverse: the whole text without a selection.
        let mut b = Buffer::new("pear\napple\nfig\n");
        b.order_lines(false);
        assert_eq!(b.text(), "apple\nfig\npear\n");
        b.order_lines(true);
        assert_eq!(b.text(), "pear\nfig\napple\n");
        // A selection's lines only, selected after.
        let mut b = Buffer::new("z\nc\nb\na\n");
        b.set_selections(&[Selection { anchor: 2, head: 5 }]);
        b.order_lines(false);
        assert_eq!(b.text(), "z\nb\nc\na\n");
        assert_eq!(b.sel.range(), 2..5);
        // Paragraphs.
        let mut b = Buffer::new("a\nb\n\nc\nd\n\ne\n");
        b.paragraph_move(true, false);
        assert_eq!(b.char_to_line_col(b.caret()).0, 2);
        b.paragraph_move(true, false);
        assert_eq!(b.char_to_line_col(b.caret()).0, 5);
        b.paragraph_move(false, true);
        assert_eq!(b.char_to_line_col(b.caret()).0, 2);
        assert_eq!(b.char_to_line_col(b.sel.anchor).0, 5, "extended");
        // The word at the caret, then wrapping.
        let mut b = Buffer::new("foo bar foo foobar foo");
        b.set_caret(1, false);
        assert!(b.find_word_at_caret());
        assert_eq!(b.sel.range(), 8..11);
        assert!(b.find_word_at_caret());
        assert_eq!(b.sel.range(), 19..22, "whole words: not foobar");
        assert!(b.find_word_at_caret());
        assert_eq!(b.sel.range(), 0..3, "wrapped");
        // Skip: after Add Next Occurrence, the newest moves on.
        let mut b = Buffer::new("x a x a x a");
        b.set_caret(2, false);
        b.add_next_occurrence();
        b.add_next_occurrence();
        assert_eq!(b.sel.range(), 6..7);
        assert!(b.skip_occurrence());
        assert_eq!(b.sel.range(), 10..11);
        assert_eq!(b.selections().len(), 2);
        // Auto-indent by brackets.
        let mut b = Buffer::new("fn f() {\nlet a = 1;\n    if x {\n  y();\n      }\n}\n");
        b.set_selections(&[Selection {
            anchor: 0,
            head: b.len_chars(),
        }]);
        b.auto_indent_lines();
        assert_eq!(
            b.text(),
            "fn f() {\n    let a = 1;\n    if x {\n        y();\n    }\n}\n"
        );
    }

    /// Tab, Enter after `{` and Backspace follow the file's indent
    /// (D-146).
    #[test]
    fn editing_follows_the_files_indent() {
        use super::{Buffer, Indent};
        let mut b = Buffer::new("");
        let mut f = b.format();
        f.indent = Indent {
            tabs: false,
            width: 2,
        };
        b.set_format(f);
        b.tab();
        assert_eq!(b.text(), "  ");
        b.tab();
        b.backspace();
        assert_eq!(b.text(), "  ", "back to the previous 2-column stop");
        b.insert("{");
        b.newline();
        assert_eq!(b.text(), "  {\n    ");
        let mut b = Buffer::new("");
        let mut f = b.format();
        f.indent.tabs = true;
        b.set_format(f);
        assert!(!b.is_modified(), "the indent isn't a change to save");
        b.insert("{");
        b.newline();
        b.tab();
        assert_eq!(b.text(), "{\n\t\t");
    }

    #[test]
    fn positions_map_from_an_earlier_splice() {
        use super::Buffer;
        let mut b = Buffer::new("hello world\n");
        let then = b.splice_seq();
        b.apply_edits(vec![(0..0, ">> ".into())], 0); // before both
        b.apply_edits(vec![(9..14, "W".into())], 0); // "world" → "W"
        assert_eq!(b.text(), ">> hello W\n");
        assert_eq!(b.map_from(then, 0), Some(3), "hello moved right");
        assert_eq!(
            b.map_from(then, 11),
            Some(10),
            "the newline after the replacement"
        );
        assert_eq!(b.map_from(b.splice_seq(), 4), Some(4), "nothing since");
    }

    #[test]
    fn saved_hash_matches_the_text_saved_whatever_the_rope_chunks() {
        use super::{Buffer, hash_text};
        // Big enough for several rope chunks.
        let text: String = (0..5000).map(|i| format!("line {i}\n")).collect();
        let mut b = Buffer::new(&text);
        assert_eq!(b.saved_hash(), None);
        b.mark_saved();
        assert_eq!(b.saved_hash(), Some(hash_text(&text)));
        b.apply_edits(vec![(0..0, "x".into())], 0);
        assert_eq!(
            b.saved_hash(),
            Some(hash_text(&text)),
            "edits don't move it"
        );
        b.mark_saved();
        assert_eq!(b.saved_hash(), Some(hash_text(&format!("x{text}"))));
    }

    #[test]
    fn markers_follow_edits() {
        use super::follow;
        // Typing into an empty marker grows it.
        assert_eq!(follow(5..5, 5..5, 3), 5..8);
        // At its end or start: grows.
        assert_eq!(follow(5..8, 8..8, 1), 5..9);
        assert_eq!(follow(5..8, 5..5, 1), 5..9);
        // Replacing it all: holds the replacement.
        assert_eq!(follow(5..8, 5..8, 2), 5..7);
        // Before it: moves; after it: stays.
        assert_eq!(follow(5..8, 1..2, 3), 7..10);
        assert_eq!(follow(5..8, 9..10, 3), 5..8);
        // Deleting inside: shrinks.
        assert_eq!(follow(5..8, 6..7, 0), 5..7);
    }

    #[test]
    fn batch_edits_are_one_undo_step() {
        let mut b = super::Buffer::new("fn main() {\n    Has\n}\n");
        let m = b.add_marker(16..19);
        // Complete `Has` to `HashMap::new()` and add the import above.
        b.apply_edits(
            vec![
                (16..19, "HashMap::new()".into()),
                (0..0, "use std::collections::HashMap;\n".into()),
            ],
            0,
        );
        assert_eq!(
            b.text(),
            "use std::collections::HashMap;\nfn main() {\n    HashMap::new()\n}\n"
        );
        assert_eq!(b.marker(m), Some(47..61), "the marker followed both edits");
        assert!(b.undo());
        assert_eq!(b.text(), "fn main() {\n    Has\n}\n");
    }

    #[test]
    fn read_only_buffers_ignore_every_edit() {
        let mut b = super::Buffer::new("fn main() {}\n");
        b.set_caret(3, false);
        b.insert("x");
        b.set_read_only(true);
        let (text, version) = (b.text(), b.version());
        b.insert("y");
        b.paste("z");
        b.newline();
        b.tab();
        b.backspace();
        b.delete_forward();
        b.delete_word_left();
        b.delete_lines();
        b.duplicate();
        assert!(!b.undo() && !b.redo());
        assert_eq!((b.text(), b.version()), (text, version));
    }

    /// Apply LSP-style changes to a plain string, as a server would.
    fn apply(text: &str, changes: &[TextChange]) -> String {
        let mut t = text.to_string();
        for c in changes {
            let offset = |(line, col): (u32, u32), t: &str| -> usize {
                let mut at = 0;
                for (i, l) in t.split_inclusive('\n').enumerate() {
                    if i == line as usize {
                        let mut units = 0;
                        for (b, ch) in l.char_indices() {
                            if units >= col {
                                return at + b;
                            }
                            units += ch.len_utf16() as u32;
                        }
                        return at + l.trim_end_matches('\n').len();
                    }
                    at += l.len();
                }
                t.len()
            };
            let (s, e) = (offset(c.start, &t), offset(c.end, &t));
            t.replace_range(s..e, &c.text);
        }
        t
    }

    #[test]
    fn tracked_changes_replay_to_the_same_text() {
        let original = "fn main() {\n    let 🦀 = 1;\n}\n";
        let mut b = Buffer::new(original);
        b.track_changes();
        // Type after the emoji (UTF-16 columns differ from chars there).
        let at = b.line_col_to_char(1, 9);
        b.set_caret(at, false);
        b.insert("x");
        b.newline();
        b.insert("y");
        b.backspace();
        b.duplicate();
        assert!(b.undo());
        assert!(b.redo());
        b.select_all();
        b.insert("replaced\n");
        assert!(b.undo());
        let changes = b.take_changes();
        assert!(changes.len() >= 7, "{changes:?}");
        assert_eq!(apply(original, &changes), b.text());
        assert!(b.take_changes().is_empty(), "drained");
        assert_eq!(
            b.utf16_position(b.line_col_to_char(1, 9)),
            (1, 10),
            "🦀 is two UTF-16 units"
        );
        assert_eq!(b.char_at_utf16(1, 10), b.line_col_to_char(1, 9));
    }

    use super::*;

    /// Move Line Up/Down (D-251): the caret's line, or the selection's,
    /// past the next; not past the first line or the final newline.
    #[test]
    fn lines_move_up_and_down_with_the_caret() {
        let mut b = buf("a\nbb\nccc\n", 3);
        b.move_lines(true);
        assert_eq!(b.text(), "a\nccc\nbb\n");
        assert_eq!(b.char_to_line_col(b.caret()), (2, 1));
        b.move_lines(true);
        assert_eq!(b.text(), "a\nccc\nbb\n", "not past the final newline");
        b.move_lines(false);
        b.move_lines(false);
        assert_eq!(b.text(), "bb\na\nccc\n");
        b.move_lines(false);
        assert_eq!(b.text(), "bb\na\nccc\n", "not past the first line");
        // A selection over two lines moves both, still selected.
        let mut b = buf("1\n2\n3\n4", 2);
        b.set_caret(6, true);
        b.move_lines(true);
        assert_eq!(b.text(), "1\n4\n2\n3");
        assert_eq!(b.selected_text(), "2\n3");
        b.undo();
        assert_eq!(b.text(), "1\n2\n3\n4", "one undo step");
    }

    /// Move Statement's swap (D-251): two blocks of lines swap, the gap
    /// between them stays, the caret goes with its block.
    #[test]
    fn line_blocks_swap_around_a_gap() {
        let mut b = buf("a1\na2\n\nb1\n", 1);
        b.swap_line_blocks(0..=1, 3..=3);
        assert_eq!(b.text(), "b1\n\na1\na2\n");
        assert_eq!(b.char_to_line_col(b.caret()), (2, 1));
        b.swap_line_blocks(0..=0, 2..=3);
        assert_eq!(b.text(), "a1\na2\n\nb1\n");
        assert_eq!(b.char_to_line_col(b.caret()), (0, 1));
    }

    /// Join Lines (D-251): indent and line ending become one space, none
    /// before `.` or after `(`; a following line comment's prefix goes.
    #[test]
    fn lines_join_with_one_space() {
        let mut b = buf("let x = a   \n    + b;\n", 0);
        b.join_lines(Some("//"));
        assert_eq!(b.text(), "let x = a + b;\n");
        assert_eq!(b.caret(), 9, "at the join");
        let mut b = buf("foo(\n    a,\n    b\n).bar\n", 0);
        b.set_caret(b.len_chars(), true);
        b.join_lines(None);
        assert_eq!(b.text(), "foo(a, b).bar\n");
        let mut b = buf("// one\n// two\n", 0);
        b.join_lines(Some("//"));
        assert_eq!(b.text(), "// one two\n");
        let mut b = buf("last\n", 0);
        b.join_lines(None);
        assert_eq!(b.text(), "last\n", "nothing after it to join");
    }

    /// Toggle Case (D-251): upper unless there's no lower case; the word
    /// at the caret without a selection.
    #[test]
    fn case_toggles_on_the_selection_or_word() {
        let mut b = buf("let someName = 1;", 6);
        b.toggle_case();
        assert_eq!(b.text(), "let SOMENAME = 1;");
        assert_eq!(b.caret(), 6);
        b.toggle_case();
        assert_eq!(b.text(), "let somename = 1;");
        b.set_caret(0, false);
        b.set_caret(3, true);
        b.toggle_case();
        assert_eq!(b.text(), "LET somename = 1;");
        assert_eq!(b.selected_text(), "LET");
    }

    /// Comment with Line Comment (D-251): at the least indent with a
    /// space, blank lines left; again uncomments; without a selection the
    /// caret moves down.
    #[test]
    fn line_comments_toggle() {
        let mut b = buf("fn a() {\n    x();\n\n        y();\n}\n", 0);
        b.set_caret(9, false);
        let end = b.rope().line_to_char(4);
        b.set_caret(end, true);
        b.toggle_line_comment("//");
        assert_eq!(b.text(), "fn a() {\n    // x();\n\n    //     y();\n}\n");
        b.toggle_line_comment("//");
        assert_eq!(b.text(), "fn a() {\n    x();\n\n        y();\n}\n");
        let mut b = buf("a\nb\n", 1);
        b.toggle_line_comment("//");
        assert_eq!(b.text(), "// a\nb\n");
        assert_eq!(b.char_to_line_col(b.caret()), (1, 1), "down a line");
        b.set_caret(0, false);
        b.toggle_line_comment("//");
        assert_eq!(b.text(), "a\nb\n");
    }

    /// Comment with Block Comment (D-251).
    #[test]
    fn block_comments_toggle() {
        let mut b = buf("f(x, y)", 2);
        b.set_caret(3, true);
        b.toggle_block_comment("/*", "*/");
        assert_eq!(b.text(), "f(/*x*/, y)");
        assert_eq!(b.selected_text(), "/*x*/");
        b.toggle_block_comment("/*", "*/");
        assert_eq!(b.text(), "f(x, y)");
        b.set_caret(7, false);
        b.toggle_block_comment("/*", "*/");
        assert_eq!(b.text(), "f(x, y)/**/");
        assert_eq!(b.caret(), 9);
    }

    fn buf(text: &str, caret: usize) -> Buffer {
        let mut b = Buffer::new(text);
        b.set_caret(caret, false);
        b
    }

    /// Carets as `|` and selections as `[..]` in the text.
    fn shown(b: &Buffer) -> String {
        let text: Vec<char> = b.text().chars().collect();
        let mut out = String::new();
        let carets = b.carets_in_order();
        for i in 0..=text.len() {
            for c in &carets {
                let r = c.range();
                if r.is_empty() && r.start == i {
                    out.push('|');
                } else if r.end == i && !r.is_empty() {
                    out.push(']');
                }
            }
            for c in &carets {
                let r = c.range();
                if !r.is_empty() && r.start == i {
                    out.push('[');
                }
            }
            if i < text.len() {
                out.push(text[i]);
            }
        }
        out
    }

    #[test]
    fn moves_go_round_rendered_doc_comments() {
        // Lines 1-2 a rendered doc comment (two rows), then `fn`.
        let mut b = buf("x\n/// a\n/// b\nfn f\n", 0);
        b.folded = Folded::from_regions(vec![Region {
            line: 1,
            hide: 1,
            extra: 1,
            opaque: true,
            above: 0,
        }]);
        b.move_caret(Motion::Down, false);
        assert_eq!(b.char_to_line_col(b.caret()).0, 3, "down: past it");
        b.move_caret(Motion::Up, false);
        assert_eq!(b.char_to_line_col(b.caret()).0, 0, "up: back over it");
        b.move_caret(Motion::LineEnd, false);
        b.move_caret(Motion::Right, false);
        assert_eq!(b.char_to_line_col(b.caret()), (3, 0), "right: across it");
        b.move_caret(Motion::Left, false);
        assert_eq!(b.char_to_line_col(b.caret()), (0, 1), "left: back across");
    }

    /// Hint rows over a line (D-481): Up and Down go over them, keeping
    /// the column; Up from a hinted first line goes to the text's start.
    #[test]
    fn moves_go_over_hint_rows() {
        let mut b = buf("fn a\nfn bb\nfn c\n", 4);
        b.folded = Folded::from_regions(vec![
            Region {
                line: 0,
                above: 1,
                ..Region::default()
            },
            Region {
                line: 1,
                above: 2,
                ..Region::default()
            },
        ]);
        b.move_caret(Motion::Down, false);
        assert_eq!(
            b.char_to_line_col(b.caret()),
            (1, 4),
            "down past two hint rows"
        );
        b.move_caret(Motion::Down, false);
        assert_eq!(b.char_to_line_col(b.caret()), (2, 4));
        b.move_caret(Motion::Up, false);
        b.move_caret(Motion::Up, false);
        assert_eq!(b.char_to_line_col(b.caret()), (0, 4), "up past them");
        b.move_caret(Motion::Up, false);
        assert_eq!(b.caret(), 0, "up over the first line's hint: its start");
    }

    #[test]
    fn moves_skip_folded_lines() {
        // Lines 1-2 folded away after line 0.
        let mut b = buf("fn a() {\n    x;\n}\nnext\n", 3);
        b.folded = Folded::new(vec![(1, 2)]);
        b.move_caret(Motion::Down, false);
        assert_eq!(b.char_to_line_col(b.caret()), (3, 3), "down over the fold");
        b.move_caret(Motion::Up, false);
        assert_eq!(b.char_to_line_col(b.caret()), (0, 3));
        b.move_caret(Motion::LineEnd, false);
        b.move_caret(Motion::Right, false);
        assert_eq!(
            b.char_to_line_col(b.caret()),
            (3, 0),
            "right: past the fold"
        );
        b.move_caret(Motion::Left, false);
        assert_eq!(
            b.char_to_line_col(b.caret()),
            (0, 8),
            "left: back before it"
        );
    }

    #[test]
    fn typing_at_three_carets_is_one_undo_step() {
        let mut b = buf("ab\ncd\nef\n", 1);
        b.toggle_caret(4);
        b.toggle_caret(7);
        assert_eq!(shown(&b), "a|b\nc|d\ne|f\n");
        b.insert("X");
        b.insert("Y");
        assert_eq!(shown(&b), "aXY|b\ncXY|d\neXY|f\n");
        b.undo();
        assert_eq!(
            shown(&b),
            "a|b\nc|d\ne|f\n",
            "both keystrokes, every caret back"
        );
        b.redo();
        assert_eq!(shown(&b), "aXY|b\ncXY|d\neXY|f\n");
    }

    #[test]
    fn carets_that_meet_become_one() {
        let mut b = buf("abc", 1);
        b.toggle_caret(2);
        assert_eq!(shown(&b), "a|b|c");
        b.backspace();
        assert_eq!(shown(&b), "|c", "both deleted, then one caret");
        assert!(!b.has_extra_carets());
    }

    #[test]
    fn every_caret_moves_and_extends() {
        let mut b = buf("one\ntwo\n", 0);
        b.clone_caret(true);
        assert_eq!(shown(&b), "|one\n|two\n");
        b.move_caret(Motion::WordRight, true);
        assert_eq!(shown(&b), "[one]\n[two]\n");
        b.move_caret(Motion::LineStart, false);
        assert_eq!(shown(&b), "|one\n|two\n");
        b.clear_extra_carets();
        assert_eq!(shown(&b), "one\n|two\n", "the newest stays");
    }

    #[test]
    fn a_line_per_caret_when_pasting_as_many_lines() {
        let mut b = buf("a\nb\nc\n", 1);
        b.toggle_caret(3);
        b.toggle_caret(5);
        b.paste("1\n2\n3\n");
        assert_eq!(b.text(), "a1\nb2\nc3\n");
        b.paste("xy");
        assert_eq!(b.text(), "a1xy\nb2xy\nc3xy\n");
    }

    #[test]
    fn next_occurrence_selects_whole_words_and_wraps() {
        let mut b = buf("foo food foo\nfoo", 13);
        assert!(b.add_next_occurrence());
        assert_eq!(shown(&b), "foo food foo\n[foo]");
        assert!(b.add_next_occurrence());
        assert_eq!(
            shown(&b),
            "[foo] food foo\n[foo]",
            "wrapped, skipping `food`"
        );
        assert!(b.add_next_occurrence());
        assert!(!b.add_next_occurrence(), "none left");
        assert_eq!(shown(&b), "[foo] food [foo]\n[foo]");
        assert!(b.remove_newest_caret());
        assert_eq!(shown(&b), "[foo] food foo\n[foo]");
        b.insert("bar");
        assert_eq!(b.text(), "bar food foo\nbar");
    }

    #[test]
    fn all_occurrences_at_once() {
        let mut b = buf("x = x + x;", 4);
        b.select_all_occurrences();
        assert_eq!(shown(&b), "[x] = [x] + [x];");
        assert_eq!(b.sel.range(), 4..5, "the primary stays where it was");
    }

    #[test]
    fn carets_at_the_ends_of_selected_lines() {
        let mut b = buf("ab\ncde\nf\n", 1);
        b.set_caret(8, true);
        b.carets_to_line_ends();
        assert_eq!(shown(&b), "ab|\ncde|\nf|\n");
    }

    #[test]
    fn column_selection_clamps_to_short_lines() {
        let mut b = buf("abcd\nx\nwxyz\n", 0);
        b.column_select((0, 1), (2, 3));
        assert_eq!(
            shown(&b),
            "a[bc]d\nx[]\nw[xy]z\n".replace("[]", "|").as_str()
        );
        assert_eq!(b.sel.range(), 8..10, "the head's line is the primary");
        b.insert("-");
        assert_eq!(b.text(), "a-d\nx-\nw-z\n");
    }

    #[test]
    fn typing_at_a_column_past_short_lines_pads_them() {
        let mut b = buf("abcd\nx\nwxyz\n", 0);
        b.column_select((0, 3), (2, 3));
        assert_eq!(b.virtual_col(), Some(3), "line 1 is shorter");
        b.insert("-");
        assert_eq!(b.text(), "abc-d\nx  -\nwxy-z\n");
        assert_eq!(b.virtual_col(), None);
        // A move ends it.
        b.column_select((0, 3), (2, 3));
        b.move_caret(Motion::Left, false);
        assert_eq!(b.virtual_col(), None);
    }

    #[test]
    fn another_view_s_edits_move_every_caret() {
        let mut a = buf("ab\ncd\n", 1);
        a.toggle_caret(4);
        let mut other = a.share();
        other.set_caret(0, false);
        other.insert("zz");
        a.catch_up();
        assert_eq!(shown(&a), "zza|b\nc|d\n");
    }

    #[test]
    fn typing_merges_into_one_undo_step() {
        let mut b = buf("", 0);
        for c in ["h", "e", "l", "l", "o"] {
            b.insert(c);
        }
        assert_eq!(b.text(), "hello");
        b.undo();
        assert_eq!(b.text(), "");
        b.redo();
        assert_eq!(b.text(), "hello");
        assert_eq!(b.caret(), 5);
    }

    #[test]
    fn caret_move_breaks_undo_group() {
        let mut b = buf("", 0);
        b.insert("ab");
        b.move_caret(Motion::Left, false);
        b.insert("X");
        assert_eq!(b.text(), "aXb");
        b.undo();
        assert_eq!(b.text(), "ab");
        b.undo();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn newline_keeps_indent_and_indents_after_brace() {
        let mut b = buf("    fn x() {", 12);
        b.newline();
        assert_eq!(b.text(), "    fn x() {\n        ");
        assert_eq!(b.char_to_line_col(b.caret()), (1, 8));
        b.insert("y");
        b.newline();
        assert_eq!(b.line(2), "        ");
    }

    fn paired(text: &str, at: usize) -> Buffer {
        let mut b = buf(text, at);
        b.set_pairs(Pairs::code());
        b
    }

    #[test]
    fn brackets_and_quotes_type_in_pairs() {
        let mut b = paired("", 0);
        for c in ["f", "(", "\"", "a"] {
            b.type_text(c);
        }
        assert_eq!(shown(&b), "f(\"a|\")");
        // The closers step over the ones already there.
        b.type_text("\"");
        b.type_text(")");
        assert_eq!(shown(&b), "f(\"a\")|");
        // One undo step for the lot.
        b.undo();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn pairs_only_where_nothing_follows() {
        // Before a word, an opener types alone.
        let mut b = paired("x", 0);
        b.type_text("(");
        assert_eq!(shown(&b), "(|x");
        // A quote after a word char (`b"`, `it's`) types alone.
        let mut b = paired("it", 2);
        b.type_text("\"");
        assert_eq!(shown(&b), "it\"|");
        // A quote inside a string closes it, unpaired.
        let mut b = paired("\"ab ", 4);
        b.type_text("\"");
        assert_eq!(shown(&b), "\"ab \"|");
        // Without pairs, typing is plain.
        let mut b = buf("", 0);
        b.type_text("(");
        assert_eq!(shown(&b), "(|");
    }

    #[test]
    fn typing_an_opener_over_a_selection_surrounds_it() {
        let mut b = paired("let x = a + b;", 8);
        b.set_caret(13, true);
        b.type_text("(");
        assert_eq!(b.text(), "let x = (a + b);");
        assert_eq!(b.sel.range(), 9..14);
    }

    #[test]
    fn backspace_in_an_empty_pair_deletes_both() {
        let mut b = paired("f()", 2);
        b.backspace();
        assert_eq!(shown(&b), "f|");
        let mut b = paired("\"\"", 1);
        b.backspace();
        assert_eq!(shown(&b), "|");
        // Between two strings it's one quote.
        let mut b = paired("\"a\"\"b\"", 3);
        b.backspace();
        assert_eq!(shown(&b), "\"a|\"b\"");
    }

    #[test]
    fn enter_between_a_pair_puts_the_closer_on_its_own_line() {
        let mut b = paired("    fn x() {}", 12);
        b.newline();
        assert_eq!(shown(&b), "    fn x() {\n        |\n    }");
        let mut b = paired("f()", 2);
        b.newline();
        assert_eq!(shown(&b), "f(\n    |\n)");
    }

    #[test]
    fn pairs_type_at_every_caret() {
        let mut b = paired("a\nb", 1);
        b.toggle_caret(3);
        b.type_text("[");
        assert_eq!(b.text(), "a[]\nb[]");
    }

    #[test]
    fn matching_brace_and_block_edges() {
        let mut b = buf("fn a() {\n    if x { y(1) }\n}", 0);
        b.set_caret(4, false); // `(`
        assert!(b.match_brace());
        assert_eq!(b.caret(), 5);
        assert!(b.match_brace(), "back again");
        assert_eq!(b.caret(), 4);
        b.set_caret(21, false); // inside `y(1)`
        assert!(b.block_edge(false));
        assert_eq!(shown(&b), "fn a() {\n    if x |{ y(1) }\n}");
        assert!(b.block_edge(false), "then the one around it");
        assert_eq!(b.caret(), 7);
        b.set_caret(21, false);
        assert!(b.block_edge(true));
        assert_eq!(shown(&b), "fn a() {\n    if x { y(1) }|\n}");
        b.set_caret(0, false);
        assert!(!b.match_brace() && !b.block_edge(false));
    }

    #[test]
    fn start_new_line_below_and_above() {
        let mut b = buf("    let a = f(x);\nz", 10);
        b.start_new_line(false);
        assert_eq!(shown(&b), "    let a = f(x);\n    |\nz");
        let mut b = buf("    let a = 1;", 8);
        b.start_new_line(true);
        assert_eq!(shown(&b), "    |\n    let a = 1;");
        // At every caret.
        let mut b = buf("a\nb", 0);
        b.toggle_caret(2);
        b.start_new_line(false);
        assert_eq!(b.text(), "a\n\nb\n");
        b.undo();
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn move_element_left_and_right() {
        let mut b = buf("f(alpha, b, c)", 3);
        assert!(b.move_element(true));
        assert_eq!(shown(&b), "f(b, a|lpha, c)");
        assert!(b.move_element(true));
        assert_eq!(shown(&b), "f(b, c, a|lpha)");
        assert!(!b.move_element(true), "the last one");
        assert!(b.move_element(false));
        assert_eq!(shown(&b), "f(b, a|lpha, c)");
        b.undo();
        assert_eq!(b.text(), "f(b, c, alpha)");
        assert!(!buf("x = 1", 1).move_element(true), "no list");
    }

    #[test]
    fn complete_current_statement() {
        let mut b = paired("    let x = f(a, [b", 15);
        b.set_statements(Statements {
            end: Some(';'),
            blocks: vec!["if".into(), "fn".into()],
        });
        b.complete_statement();
        assert_eq!(shown(&b), "    let x = f(a, [b]);|");
        // Complete already: a new line.
        b.complete_statement();
        assert_eq!(shown(&b), "    let x = f(a, [b]);\n    |");
        // A block word: its block, the caret inside.
        let mut b = paired("    if a == b", 6);
        b.set_statements(Statements {
            end: Some(';'),
            blocks: vec!["if".into()],
        });
        b.complete_statement();
        assert_eq!(shown(&b), "    if a == b {\n        |\n    }");
        // A block opened: into it.
        let mut b = paired("fn a() {", 2);
        b.complete_statement();
        assert_eq!(shown(&b), "fn a() {\n    |\n}");
        // No statement end (the language has none): only the brackets.
        let mut b = paired("print(x", 3);
        b.complete_statement();
        assert_eq!(shown(&b), "print(x)|");
    }

    #[test]
    fn paste_lines_and_blocks_in_code() {
        // A line copied whole goes above the caret's line.
        let mut b = paired("one\ntwo", 5);
        b.paste_smart("zero\n", true);
        assert_eq!(shown(&b), "one\nzero\nt|wo");
        // A block moves to the caret line's indent.
        let mut b = paired("fn a() {\n    \n}", 13);
        b.paste_smart("if x {\n            y();\n        }", false);
        assert_eq!(b.text(), "fn a() {\n    if x {\n        y();\n    }\n}");
        // Plain text: as it is.
        let mut b = buf("    ", 4);
        b.paste_smart("a\n        b", false);
        assert_eq!(b.text(), "    a\n        b");
    }

    /// Trailing spaces stripped as saving does (D-593): off changed lines
    /// only (all of them before a first save), the caret's line kept, one
    /// undo step.
    #[test]
    fn trailing_spaces_strip_from_changed_lines() {
        let mut b = buf("a  \nb\nc\n", 0);
        b.mark_saved();
        b.set_caret(5, false); // the end of line 1
        b.insert("x  ");
        b.set_caret(10, false); // the end of line 2
        b.insert("y  ");
        assert_eq!(b.text(), "a  \nbx  \ncy  \n");
        // The caret on line 2: kept; line 0 wasn't changed.
        assert!(b.strip_trailing_spaces(false, true));
        assert_eq!(b.text(), "a  \nbx\ncy  \n");
        assert_eq!(
            b.char_to_line_col(b.caret()),
            (2, 4),
            "the caret where it was"
        );
        b.undo();
        assert_eq!(b.text(), "a  \nbx  \ncy  \n");
        assert!(b.strip_trailing_spaces(true, false));
        assert_eq!(b.text(), "a\nbx\ncy\n");
        assert!(!b.strip_trailing_spaces(true, false), "nothing left");
        // Never saved: every line counts.
        let mut b = buf("p \nq \n", 0);
        assert!(b.strip_trailing_spaces(false, false));
        assert_eq!(b.text(), "p\nq\n");
    }

    #[test]
    fn backspace_in_indent_deletes_to_tab_stop() {
        let mut b = buf("        x", 8);
        b.backspace();
        assert_eq!(b.text(), "    x");
        b.set_caret(2, false);
        b.backspace();
        assert_eq!(b.text(), "  x");
    }

    #[test]
    fn vertical_motion_keeps_goal_column() {
        let mut b = buf("long line here\nab\nanother long line", 10);
        b.move_caret(Motion::Down, false);
        assert_eq!(b.char_to_line_col(b.caret()), (1, 2));
        b.move_caret(Motion::Down, false);
        assert_eq!(b.char_to_line_col(b.caret()), (2, 10));
    }

    #[test]
    fn word_motion_and_selection() {
        let mut b = buf("let foo_bar = 42;", 0);
        b.move_caret(Motion::WordRight, false);
        assert_eq!(b.caret(), 4);
        b.move_caret(Motion::WordRight, true);
        assert_eq!(b.selected_text(), "foo_bar ");
        b.select_word(6);
        assert_eq!(b.selected_text(), "foo_bar");
        b.set_caret(13, false);
        b.move_caret(Motion::WordLeft, false);
        assert_eq!(b.caret(), 12); // before "="
    }

    /// Adding selections (S23): a drag from a new caret, a word, and
    /// another rectangular block, each keeping the others.
    #[test]
    fn selections_are_added_to_the_others() {
        let mut b = buf("alpha beta\ngamma delta\nepsilon\n", 0);
        b.set_selections(&[Selection { anchor: 0, head: 5 }]);
        b.toggle_caret(6);
        b.extend_primary(10);
        let texts = |b: &Buffer| -> Vec<String> {
            let mut v = b.selections();
            v.sort_by_key(|s| s.range().start);
            v.iter()
                .map(|s| b.rope().slice(s.range()).to_string())
                .collect()
        };
        assert_eq!(texts(&b), ["alpha", "beta"]);
        b.add_word_selection(13);
        assert_eq!(b.selections().len(), 3);
        assert_eq!(b.selected_text(), "gamma", "the newest is the primary");
        let keep = b.selections();
        b.column_select_keeping(&keep, (2, 0), (2, 3));
        assert_eq!(texts(&b), ["alpha", "beta", "gamma", "eps"]);
    }

    /// Virtual space (S23): → past the end, ↑↓ keeping the column there,
    /// ← and Backspace back, typing padding with spaces; off, none.
    #[test]
    fn virtual_space_lets_the_caret_past_the_end() {
        let mut b = buf("ab\nlonger line\nx\n", 2);
        b.virtual_space = true;
        b.move_caret(Motion::Right, false);
        b.move_caret(Motion::Right, false);
        assert_eq!(b.caret(), 2, "still at the end");
        assert_eq!(b.virtual_col(), Some(4));
        b.move_caret(Motion::Left, false);
        assert_eq!(b.virtual_col(), Some(3));
        b.backspace();
        assert_eq!(b.virtual_col(), None, "back at the end");
        assert_eq!(b.text(), "ab\nlonger line\nx\n", "nothing deleted");
        // Down from column 9 of line 1 to the one-char line 2.
        b.set_caret(b.line_col_to_char(1, 9), false);
        b.move_caret(Motion::Down, false);
        assert_eq!(b.char_to_line_col(b.caret()), (2, 1));
        assert_eq!(b.virtual_col(), Some(9));
        b.insert("!");
        assert_eq!(b.line(2), "x        !");
        // A click past the end.
        b.set_caret(1, false);
        b.set_caret(2, false);
        b.place_virtual(6);
        assert_eq!(b.virtual_col(), Some(6));
        // Off: → goes on to the next line.
        b.virtual_space = false;
        b.set_caret(2, false);
        b.move_caret(Motion::Right, false);
        assert_eq!(b.caret(), 3);
        assert_eq!(b.virtual_col(), None);
    }

    /// CamelHumps (S23): moves, deletes and a hump's selection stop at
    /// the humps of camelCase, acronyms and snake_case.
    #[test]
    fn camel_humps_stop_inside_words() {
        let mut b = buf("let parseHTTPRequest = my_var_name;", 4);
        b.camel_humps = true;
        let mut stops = Vec::new();
        for _ in 0..4 {
            b.move_caret(Motion::WordRight, false);
            stops.push(b.caret());
        }
        // parse|HTTP|Request = |my… (the last hump's end on to the next
        // word, as without humps).
        assert_eq!(stops, [9, 13, 21, 23]);
        b.set_caret(20, false);
        b.move_caret(Motion::WordLeft, false);
        assert_eq!(b.caret(), 13, "back to Request");
        b.move_caret(Motion::WordLeft, false);
        assert_eq!(b.caret(), 9, "back to HTTP");
        // snake_case: my|_|var…
        b.set_caret(23, false);
        b.move_caret(Motion::WordRight, false);
        assert_eq!(b.caret(), 25);
        b.move_caret(Motion::WordRight, false);
        assert_eq!(b.caret(), 26);
        // Off: the whole name.
        b.camel_humps = false;
        b.set_caret(4, false);
        b.move_caret(Motion::WordRight, false);
        assert_eq!(b.caret(), 21);
        // A hump selected.
        b.select_hump(15);
        assert_eq!(b.selected_text(), "Request");
        b.select_hump(10);
        assert_eq!(b.selected_text(), "HTTP");
        b.select_hump(1);
        assert_eq!(b.selected_text(), "let");
        // Delete to Word End and Start, by humps.
        b.camel_humps = true;
        b.set_caret(4, false);
        b.delete_word_right();
        assert_eq!(b.text(), "let HTTPRequest = my_var_name;");
        b.set_caret(15, false);
        b.delete_word_left();
        assert_eq!(b.text(), "let HTTP = my_var_name;");
    }

    #[test]
    fn smart_home_toggles_between_indent_and_column_zero() {
        let mut b = buf("    code", 6);
        b.move_caret(Motion::LineStart, false);
        assert_eq!(b.caret(), 4);
        b.move_caret(Motion::LineStart, false);
        assert_eq!(b.caret(), 0);
    }

    #[test]
    fn duplicate_and_delete_lines() {
        let mut b = buf("a\nb\nc", 2);
        b.duplicate();
        assert_eq!(b.text(), "a\nb\nb\nc");
        assert_eq!(b.char_to_line_col(b.caret()).0, 2);
        b.delete_lines();
        assert_eq!(b.text(), "a\nb\nc");
        b.set_caret(4, false); // "c", last line
        b.delete_lines();
        assert_eq!(b.text(), "a\nb");
        b.undo();
        b.undo();
        b.undo();
        assert_eq!(b.text(), "a\nb\nc");
    }

    #[test]
    fn longest_line_follows_every_kind_of_edit() {
        // Against a full rescan after each of many edits: inserting and
        // removing lines, joining them, CRLF, at the start and the end.
        let mut b = buf("ab\r\nabcd\n\nxyz", 0);
        let scan = |b: &Buffer| {
            (0..b.line_count())
                .map(|l| b.line_len(l))
                .max()
                .unwrap_or(0)
        };
        assert_eq!(b.longest_line_chars(), scan(&b));
        let mut seed = 7u64;
        for i in 0..400 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let len = b.len_chars();
            let a = (seed >> 33) as usize % (len + 1);
            let e = (a + (seed >> 20) as usize % 6).min(len);
            let text = ["", "x", "\n", "yyyyyyyyy", "\r\n", "q\nqq\n"][(seed >> 40) as usize % 6];
            b.set_caret(a, false);
            b.set_caret(e, true);
            b.insert(text);
            if i % 7 == 0 {
                b.undo();
            }
            assert_eq!(
                b.longest_line_chars(),
                scan(&b),
                "after edit {i}: {:?}",
                b.text()
            );
        }
    }

    #[test]
    fn longest_line_tracks_edits() {
        let mut b = buf("ab\nabcd\n", 0);
        assert_eq!(b.longest_line_chars(), 4);
        b.insert("xxxxxx");
        assert_eq!(b.longest_line_chars(), 8);
        b.undo();
        assert_eq!(b.longest_line_chars(), 4);
    }

    #[test]
    fn unicode_columns_and_bytes() {
        let b = Buffer::new("é日x\n");
        assert_eq!(b.line_len(0), 3);
        assert_eq!(b.line_col_to_byte(0, 2), 5);
        assert_eq!(b.line_byte_to_col(0, 5), 2);
    }

    #[test]
    fn selection_replaced_by_typing_and_undone_in_one_step() {
        let mut b = buf("hello world", 0);
        b.select_word(0);
        b.insert("bye");
        assert_eq!(b.text(), "bye world");
        b.undo();
        assert_eq!(b.text(), "hello world");
        assert_eq!(b.selected_text(), "hello");
    }

    #[test]
    fn typing_and_deleting_count_as_typed_undo_and_paste_dont() {
        let mut b = Buffer::new("ab");
        b.set_caret(2, false);
        b.insert("c");
        assert!(b.typed());
        b.backspace();
        assert!(b.typed(), "backspace refilters completion");
        b.undo();
        assert!(!b.typed());
        b.paste("xyz");
        assert!(!b.typed());
        b.apply_edits(vec![(0..0, "use a;\n".into())], 0);
        assert!(!b.typed());
    }

    #[test]
    fn two_views_share_text_and_undo_each_keeping_its_caret() {
        let mut a = Buffer::new("one\ntwo\nthree\n");
        a.track_changes();
        let mut b = a.share();
        assert!(a.shares_text_with(&b));
        // b's caret on "three"; a types on line 1.
        b.set_caret(b.line_col_to_char(2, 2), false);
        a.set_caret(0, false);
        a.insert("// ");
        assert_eq!(b.text(), "// one\ntwo\nthree\n");
        assert_eq!(b.version(), a.version());
        // b's caret follows the text it was in; its dirty range covers
        // the change made through a.
        b.catch_up();
        assert_eq!(b.char_to_line_col(b.caret()), (2, 2));
        assert_eq!(b.take_dirty(), Some(0..3));
        // b types; a's caret (after "// ") stays put, being before it.
        b.insert("X");
        a.catch_up();
        assert_eq!(a.caret(), 3);
        assert_eq!(a.text(), "// one\ntwo\nthXree\n");
        // One undo history: undo in a takes back b's typing first.
        a.undo();
        assert_eq!(b.text(), "// one\ntwo\nthree\n");
        a.undo();
        assert_eq!(b.text(), "one\ntwo\nthree\n");
        // One change log, drained once, for both views' edits.
        assert_eq!(b.take_changes().len(), 4);
        assert!(a.take_changes().is_empty());
        // Read-only is the text's.
        a.set_read_only(true);
        b.insert("no");
        assert_eq!(a.text(), "one\ntwo\nthree\n");
    }

    #[test]
    fn the_dirty_range_covers_every_change_in_the_current_text() {
        let mut b = Buffer::new("aaaa\nbbbb\ncccc\n");
        assert_eq!(b.take_dirty(), None);
        // Two edits apart: the range spans both, in the new text.
        b.apply_edits(vec![(0..0, "X\n".into()), (10..14, "".into())], 0);
        assert_eq!(b.text(), "X\naaaa\nbbbb\n\n");
        assert_eq!(b.take_dirty(), Some(0..12));
        assert_eq!(b.take_dirty(), None, "taken");
        // An undo far from the caret is dirty where it changed, not at
        // the caret.
        b.set_caret(b.len_chars(), false);
        b.undo();
        assert_eq!(b.text(), "aaaa\nbbbb\ncccc\n");
        assert_eq!(b.take_dirty(), Some(0..14));
    }
}
