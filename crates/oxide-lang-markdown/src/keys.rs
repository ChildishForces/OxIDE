//! Markdown's smart keys (D-674), as IntelliJ's Editor ▸ General ▸
//! Smart Keys ▸ Markdown: lists go on with Enter and renumber as you
//! type, Backspace takes a bullet off, Tab and ⇧Tab move an item in and
//! out under its neighbours; in a table Tab and ⇧Tab move between
//! cells, ⇧Enter adds a row, Enter in a cell writes `<br/>`, and the
//! columns line up again as you type.

use oxide_syntax::Rope;
use oxide_text::{Key, KeyHook, Typed};
use oxide_workbench::settings::{SettingDef, Settings};

use crate::table;

/// The Smart Keys page for Markdown.
pub const PAGE: &str = "Editor/Smart Keys/Markdown";

const REFORMAT_TABLE: &str = "markdown.keys.table.reformat";
const TABLE_BR: &str = "markdown.keys.table.lineBreak";
const TABLE_ROW: &str = "markdown.keys.table.shiftEnter";
const TABLE_TAB: &str = "markdown.keys.table.tab";
const LIST_INDENT: &str = "markdown.keys.list.indent";
const LIST_ENTER: &str = "markdown.keys.list.enter";
const RENUMBER: &str = "markdown.keys.list.renumber";
const NUMBERING: &str = "markdown.keys.list.numbering";
/// Bold and italic with `*` or `_` (the toolbar's, D-675).
pub const EMPHASIS: &str = "markdown.keys.emphasis";

pub fn settings() -> Vec<SettingDef> {
    let tables = |key, title, help| SettingDef::bool(key, title, PAGE, true).help(help);
    let mut v = vec![
        tables(REFORMAT_TABLE, "Reformat table when typing", "A table's columns line up again as you type in it."),
        tables(
            TABLE_BR,
            "Insert HTML line break ('<br/>') instead of new line inside table cells",
            "Enter inside a cell writes `<br/>`, a line break the rendered table keeps.",
        ),
        tables(TABLE_ROW, "Use Shift+Enter to insert new table row", "⇧Enter in a table adds a row under the caret's."),
        tables(TABLE_TAB, "Use Tab/Shift+Tab to navigate table cells", "Tab goes to the next cell, ⇧Tab to the previous one; Tab in the last cell adds a row."),
        tables(LIST_INDENT, "Adjust indentation on type", "Tab and ⇧Tab move a list item in under the one before it and out again, to the indent the list's nesting needs."),
        tables(LIST_ENTER, "Use smart Enter and Backspace", "Enter in a list item starts the next item (or ends the list on an empty one); Backspace after a bullet takes the bullet off."),
        tables(RENUMBER, "Renumber list when typing", "A numbered list's items are numbered again when one is added, removed or moved."),
        SettingDef::choice(
            NUMBERING,
            "List numerating",
            PAGE,
            &[
                ("sequential", "Sequentially"),
                ("ones", "With '1.'"),
                ("previous", "With previous number"),
            ],
            "sequential",
        )
        .help("How numbered lists are numbered as you type: 1., 2., 3.; every item 1.; or each new item the number before it."),
        SettingDef::choice(
            EMPHASIS,
            "Emphasis style",
            PAGE,
            &[("asterisks", "Asterisks (*)"), ("underscores", "Underscores (_)")],
            "asterisks",
        )
        .help("What bold and italic are written with when the toolbar or its keys add them."),
    ];
    for d in &mut v {
        d.section = if d.key.contains(".table.") {
            "Tables"
        } else if d.key.contains(".list.") {
            "Lists"
        } else {
            "Other"
        };
    }
    v
}

/// How lists are numbered as you type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbering {
    Sequential,
    Ones,
    Previous,
}

/// The Smart Keys settings in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub reformat_table: bool,
    pub table_br: bool,
    pub table_row: bool,
    pub table_tab: bool,
    pub list_indent: bool,
    pub list_enter: bool,
    pub renumber: bool,
    pub numbering: Numbering,
    /// Wrap on typing at this margin (D-679; `None`: off).
    pub wrap_at: Option<usize>,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            reformat_table: true,
            table_br: true,
            table_row: true,
            table_tab: true,
            list_indent: true,
            list_enter: true,
            renumber: true,
            numbering: Numbering::Sequential,
            wrap_at: None,
        }
    }
}

impl Keys {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            reformat_table: s.bool(REFORMAT_TABLE),
            table_br: s.bool(TABLE_BR),
            table_row: s.bool(TABLE_ROW),
            table_tab: s.bool(TABLE_TAB),
            list_indent: s.bool(LIST_INDENT),
            list_enter: s.bool(LIST_ENTER),
            renumber: s.bool(RENUMBER),
            numbering: match s.text(NUMBERING).as_str() {
                "ones" => Numbering::Ones,
                "previous" => Numbering::Previous,
                _ => Numbering::Sequential,
            },
            wrap_at: s
                .bool("markdown.format.wrapOnTyping")
                .then(|| crate::format::margin(s)),
        }
    }
}

/// The hook for Markdown files (`KeysContribution::make`).
pub fn make(s: &Settings) -> Option<KeyHook> {
    // Made again whenever the settings change: running commands keeps
    // the ones it needs then (D-678).
    crate::run::observe(s);
    let keys = Keys::from_settings(s);
    Some(std::sync::Arc::new(
        move |rope: &Rope, sel: std::ops::Range<usize>, key: Key| handle(&keys, rope, sel, key),
    ))
}

/// What `key` does at `sel` (chars) in Markdown, if anything of its own.
pub fn handle(keys: &Keys, rope: &Rope, sel: std::ops::Range<usize>, key: Key) -> Option<Typed> {
    if !sel.is_empty() {
        return None;
    }
    let at = sel.start;
    let line = rope.char_to_line(at);
    if in_code_block(rope, line) {
        return None;
    }
    if let Some(t) = table::Table::at(rope, line) {
        return table_key(keys, rope, &t, at, key);
    }
    if let (Key::Char(c), Some(margin)) = (key, keys.wrap_at)
        && let Some(t) = wrap_on_typing(rope, line, at, c, margin)
    {
        return Some(t);
    }
    list_key(keys, rope, line, at, key)
}

/// Wrap on typing (D-679): `c` typed at `at` takes the line past
/// `margin`, so it breaks at the last space that fits, the next line
/// starting as a continuation (a list item's text column, a quote's
/// `>`).
fn wrap_on_typing(rope: &Rope, line: usize, at: usize, c: char, margin: usize) -> Option<Typed> {
    if c.is_whitespace() {
        return None;
    }
    let start = rope.line_to_char(line);
    let text = line_text(rope, line);
    let col = at - start;
    let mut chars: Vec<char> = text.chars().collect();
    if chars.len() < margin || col < margin || crate::outline::atx(&text).is_some() {
        return None;
    }
    chars.insert(col, c);
    let (first, cont) = crate::format::prefixes(&text);
    let min = first.chars().count();
    // The last space at or before the margin, after the prefix.
    let space = (min..=margin.min(chars.len() - 1))
        .rev()
        .find(|&i| chars[i] == ' ')?;
    if space >= col {
        return None;
    }
    Some(Typed {
        edits: vec![
            (start + space..start + space + 1, format!("\n{cont}")),
            (at..at, c.to_string()),
        ],
        caret: at + 1 + cont.chars().count(),
    })
}

/// Whether `line` is inside a fenced code block.
fn in_code_block(rope: &Rope, line: usize) -> bool {
    let mut fence: Option<(char, usize)> = None;
    for l in 0..line.min(rope.len_lines()) {
        let text = rope.line(l).to_string();
        let t = text.trim_start();
        if text.len() - t.len() > 3 {
            continue;
        }
        let c = match t.chars().next() {
            Some(c @ ('`' | '~')) => c,
            _ => continue,
        };
        let n = t.chars().take_while(|x| *x == c).count();
        if n < 3 {
            continue;
        }
        match fence {
            None => fence = Some((c, n)),
            Some((fc, fnn)) if fc == c && n >= fnn && t[n..].trim().is_empty() => fence = None,
            _ => {}
        }
    }
    fence.is_some()
}

// ---- Lists ----

/// A list item's line: its indent, marker, the task box after it, and
/// where its text starts (chars from the line's start).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub indent: usize,
    /// `-`, `*`, `+`, or a number with `.` or `)`.
    pub bullet: char,
    pub number: Option<u64>,
    pub task: Option<bool>,
    /// Chars from the line's start to the text after the marker (and the
    /// task box).
    pub content: usize,
    /// Chars of the marker itself (`-`, `12.`).
    pub marker_len: usize,
    /// Where the item's own text starts, a task box being part of it:
    /// where items nested in it are indented to.
    pub text_start: usize,
}

impl Item {
    /// The marker for the item after this one (D-674): the same bullet,
    /// the next number as the numbering says, an open task box.
    fn next_marker(&self, numbering: Numbering) -> String {
        let mut m = match self.number {
            Some(n) => {
                let k = match numbering {
                    Numbering::Sequential => n + 1,
                    Numbering::Ones => 1,
                    Numbering::Previous => n,
                };
                format!("{k}{} ", self.bullet)
            }
            None => format!("{} ", self.bullet),
        };
        if self.task.is_some() {
            m.push_str("[ ] ");
        }
        m
    }
}

/// `text` (a line) as a list item, if it is one.
pub fn item(text: &str) -> Option<Item> {
    let indent = text.chars().take_while(|c| *c == ' ').count();
    let rest = &text[indent..];
    let (bullet, number, mlen) = match rest.chars().next()? {
        c @ ('-' | '*' | '+') => (c, None, 1),
        c if c.is_ascii_digit() => {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            if digits > 9 {
                return None;
            }
            let d = rest[digits..].chars().next()?;
            if d != '.' && d != ')' {
                return None;
            }
            (d, rest[..digits].parse().ok(), digits + 1)
        }
        _ => return None,
    };
    let after = &rest[mlen..];
    let after = after.trim_end_matches(['\n', '\r']);
    if !(after.is_empty() || after.starts_with(' ') || after.starts_with('\t')) {
        return None;
    }
    // `---` is a rule, `- - -` too.
    if number.is_none()
        && rest.trim_end().chars().all(|c| c == bullet || c == ' ')
        && rest.trim_end().chars().filter(|c| *c == bullet).count() >= 3
    {
        return None;
    }
    let spaces = after
        .chars()
        .take_while(|c| *c == ' ')
        .count()
        .min(4)
        .max(usize::from(!after.is_empty()));
    let text_start = indent + mlen + spaces;
    let mut content = text_start;
    let tail = &after[spaces.min(after.len())..];
    let task = if tail.starts_with("[ ] ") || tail == "[ ]" {
        Some(false)
    } else if tail.starts_with("[x] ") || tail.starts_with("[X] ") || tail == "[x]" || tail == "[X]"
    {
        Some(true)
    } else {
        None
    };
    if task.is_some() {
        content += tail.len().min(4);
    }
    Some(Item {
        indent,
        bullet,
        number,
        task,
        content,
        marker_len: mlen,
        text_start,
    })
}

fn line_text(rope: &Rope, l: usize) -> String {
    let t = rope.line(l).to_string();
    t.trim_end_matches(['\n', '\r']).to_string()
}

fn list_key(keys: &Keys, rope: &Rope, line: usize, at: usize, key: Key) -> Option<Typed> {
    let start = rope.line_to_char(line);
    let col = at - start;
    let text = line_text(rope, line);
    let len = text.chars().count();
    match key {
        Key::Enter if keys.list_enter => {
            if let Some(it) = item(&text) {
                if col < it.content {
                    return None;
                }
                let body: String = text.chars().skip(it.content).collect();
                if body.trim().is_empty() && col >= len {
                    // An empty item ends the list: its bullet goes; nested,
                    // it moves out a level.
                    return Some(Typed {
                        edits: vec![(start..start + len, String::new())],
                        caret: start,
                    });
                }
                let marker = it.next_marker(keys.numbering);
                let insert = format!("\n{}{marker}", " ".repeat(it.indent));
                let caret = at + insert.chars().count();
                // Text after the caret goes down with the new item, the
                // spaces before it dropped.
                let tail_ws = text.chars().skip(col).take_while(|c| *c == ' ').count();
                let mut edits = vec![(at..at + tail_ws, insert)];
                if keys.renumber && it.number.is_some() {
                    edits.extend(renumber_after(rope, line, &it, keys.numbering, 1));
                }
                return Some(Typed {
                    edits: merge(edits),
                    caret,
                });
            }
            // A block quote goes on.
            let q = quote_prefix(&text);
            if q > 0 && col >= q {
                let body: String = text.chars().skip(q).collect();
                if body.trim().is_empty() && col >= len {
                    return Some(Typed {
                        edits: vec![(start..start + len, String::new())],
                        caret: start,
                    });
                }
                let prefix: String = text.chars().take(q).collect();
                let insert = format!("\n{prefix}");
                return Some(Typed {
                    caret: at + insert.chars().count(),
                    edits: vec![(at..at, insert)],
                });
            }
            None
        }
        Key::Backspace if keys.list_enter => {
            let it = item(&text)?;
            if col != it.content || col == 0 {
                return None;
            }
            // The bullet (and task box) off; its text stays where it was.
            let mut edits = vec![(start + it.indent..start + it.content, String::new())];
            if keys.renumber && it.number.is_some() {
                edits.extend(renumber_after(rope, line, &it, keys.numbering, -1));
            }
            Some(Typed {
                edits: merge(edits),
                caret: start + it.indent,
            })
        }
        Key::Tab | Key::BackTab if keys.list_indent => {
            let it = item(&text)?;
            if col > it.content {
                return None;
            }
            let new_indent = if key == Key::Tab {
                // Under the item before it, at its text.
                let prev = previous_item(rope, line, it.indent, true)?;
                if prev.indent > it.indent {
                    return None;
                }
                prev.text_start
            } else {
                if it.indent == 0 {
                    return None;
                }
                // Level with its parent.
                previous_item(rope, line, it.indent, false)
                    .map(|p| p.indent)
                    .unwrap_or(0)
            };
            let mut shift = new_indent as isize - it.indent as isize;
            // A numbered item moved in starts its own list at 1.
            let edit = match it.number {
                Some(n) if key == Key::Tab && n != 1 => {
                    let d = n.to_string().chars().count();
                    shift += 1 - d as isize;
                    (
                        start..start + it.indent + d,
                        format!("{}1", " ".repeat(new_indent)),
                    )
                }
                _ => (start..start + it.indent, " ".repeat(new_indent)),
            };
            Some(Typed {
                edits: vec![edit],
                caret: (at as isize + shift).max(start as isize) as usize,
            })
        }
        _ => None,
    }
}

/// How many chars of `text` are block-quote markers (`> > `).
fn quote_prefix(text: &str) -> usize {
    let mut n = 0;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i] == ' ' && i < 3 {
        i += 1;
    }
    while i < chars.len() && chars[i] == '>' {
        i += 1;
        if i < chars.len() && chars[i] == ' ' {
            i += 1;
        }
        n = i;
    }
    n
}

/// The nearest item above `line` that's a sibling (indented the same, or
/// for `sibling` false: less, its parent), stopping at a blank line
/// followed by unindented text.
fn previous_item(rope: &Rope, line: usize, indent: usize, sibling: bool) -> Option<Item> {
    for l in (0..line).rev() {
        let text = line_text(rope, l);
        if text.trim().is_empty() {
            continue;
        }
        match item(&text) {
            Some(it) if sibling && it.indent <= indent => {
                return (it.indent == indent || it.content <= indent + 4).then_some(it);
            }
            Some(it) if !sibling && it.indent < indent => return Some(it),
            Some(_) => {}
            None => {
                let ind = text.chars().take_while(|c| *c == ' ').count();
                if ind == 0 {
                    return None;
                }
            }
        }
    }
    None
}

/// Edits renumbering the items after `line` in its list, as if one were
/// added (`delta` 1) or taken away (-1) after `it`.
fn renumber_after(
    rope: &Rope,
    line: usize,
    it: &Item,
    numbering: Numbering,
    delta: i64,
) -> Vec<(std::ops::Range<usize>, String)> {
    let Some(n) = it.number else {
        return Vec::new();
    };
    if numbering != Numbering::Sequential {
        return Vec::new();
    }
    let mut next = n as i64 + delta + 1;
    if delta < 0 {
        next = n as i64;
    }
    let mut out = Vec::new();
    for l in line + 1..rope.len_lines() {
        let text = line_text(rope, l);
        if text.trim().is_empty() {
            continue;
        }
        match item(&text) {
            Some(x) if x.indent == it.indent => {
                let Some(old) = x.number else { break };
                if x.bullet != it.bullet {
                    break;
                }
                let want = next.max(0) as u64;
                if old != want {
                    let s = rope.line_to_char(l) + x.indent;
                    let d = old.to_string().chars().count();
                    out.push((s..s + d, want.to_string()));
                }
                next += 1;
            }
            Some(x) if x.indent > it.indent => {}
            Some(_) => break,
            None => {
                let ind = text.chars().take_while(|c| *c == ' ').count();
                if ind <= it.indent {
                    break;
                }
            }
        }
    }
    out
}

/// Edits sorted and kept apart (none overlapping).
fn merge(
    mut edits: Vec<(std::ops::Range<usize>, String)>,
) -> Vec<(std::ops::Range<usize>, String)> {
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    edits
}

// ---- Tables ----

fn table_key(keys: &Keys, rope: &Rope, t: &table::Table, at: usize, key: Key) -> Option<Typed> {
    let (row, cell, offset) = t.position(rope, at)?;
    match key {
        Key::Tab | Key::BackTab if keys.table_tab => {
            let cols = t.columns();
            let rows = t.rows.len();
            let (mut r, mut c) = (row, cell as isize);
            c += if key == Key::Tab { 1 } else { -1 };
            if c >= cols as isize {
                c = 0;
                r += 1;
            } else if c < 0 {
                if r == 0 {
                    return Some(Typed {
                        edits: Vec::new(),
                        caret: at,
                    });
                }
                c = cols as isize - 1;
                r -= 1;
            }
            // The delimiter row isn't a row of cells.
            if r == t.delimiter {
                r = if key == Key::Tab {
                    r + 1
                } else {
                    r.saturating_sub(1)
                };
            }
            if r >= rows {
                // Past the last cell: a new row.
                return Some(new_row(keys, rope, t, rows - 1));
            }
            let fmt = if keys.reformat_table {
                t.formatted()
            } else {
                t.clone()
            };
            let caret = fmt.cell_start(r, c as usize);
            Some(Typed {
                edits: replace_table(rope, t, &fmt),
                caret: t.start_char(rope) + caret,
            })
        }
        Key::ShiftEnter if keys.table_row => Some(new_row(keys, rope, t, row)),
        Key::Enter if keys.table_br => {
            // At the row's end: a new line, as anywhere.
            let line_end = t.row_end_char(rope, row);
            if at >= line_end || cell >= t.columns() {
                return None;
            }
            let _ = offset;
            insert_in_table(keys, rope, t, at, "<br/>")
        }
        Key::Char(c) if keys.reformat_table && c != '\n' => {
            insert_in_table(keys, rope, t, at, &c.to_string())
        }
        Key::Backspace if keys.reformat_table => {
            if offset == 0 {
                return None;
            }
            let mut text = t.text.clone();
            let rel = at - t.start_char(rope);
            let b = char_to_byte(&text, rel);
            let a = char_to_byte(&text, rel - 1);
            if &text[a..b] == "|" {
                return None;
            }
            text.replace_range(a..b, "");
            reformatted(rope, t, &text, rel - 1)
        }
        _ => None,
    }
}

/// A new empty row after row `after`, the caret in its first cell.
fn new_row(keys: &Keys, rope: &Rope, t: &table::Table, after: usize) -> Typed {
    let mut fmt = if keys.reformat_table {
        t.formatted()
    } else {
        t.clone()
    };
    let after = if after == 0 && t.delimiter == 1 {
        1
    } else {
        after
    };
    fmt.insert_row(after + 1);
    let fmt = if keys.reformat_table {
        fmt.formatted()
    } else {
        fmt
    };
    Typed {
        edits: replace_table(rope, t, &fmt),
        caret: t.start_char(rope) + fmt.cell_start(after + 1, 0),
    }
}

/// `s` typed at char `at`, the table lined up again around it.
fn insert_in_table(
    keys: &Keys,
    rope: &Rope,
    t: &table::Table,
    at: usize,
    s: &str,
) -> Option<Typed> {
    let rel = at - t.start_char(rope);
    let mut text = t.text.clone();
    let b = char_to_byte(&text, rel);
    text.insert_str(b, s);
    if !keys.reformat_table {
        return Some(Typed {
            edits: vec![(at..at, s.to_string())],
            caret: at + s.chars().count(),
        });
    }
    reformatted(rope, t, &text, rel + s.chars().count())
}

/// The table's text `new` (the caret at char `caret` in it) lined up,
/// as edits over the old one.
fn reformatted(rope: &Rope, t: &table::Table, new: &str, caret: usize) -> Option<Typed> {
    let parsed = table::Table::parse(new, t.start_line)?;
    let (row, cell, offset) = parsed.position_in(caret)?;
    let fmt = parsed.formatted();
    let caret = fmt.cell_start(row, cell) + offset.min(fmt.cell_len(row, cell));
    Some(Typed {
        edits: replace_table(rope, t, &fmt),
        caret: t.start_char(rope) + caret,
    })
}

fn replace_table(
    rope: &Rope,
    old: &table::Table,
    new: &table::Table,
) -> Vec<(std::ops::Range<usize>, String)> {
    let start = old.start_char(rope);
    let len = old.text.chars().count();
    if old.text == new.text {
        return Vec::new();
    }
    vec![(start..start + len, new.text.clone())]
}

fn char_to_byte(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map_or(s.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply `key` at the `|` in `text` (the caret's mark), giving the
    /// text with the caret marked again.
    fn press(text: &str, key: Key) -> Option<String> {
        let at = text.find('‸').unwrap();
        let clean = text.replace('‸', "");
        let rope = Rope::from_str(&clean);
        let at = rope.byte_to_char(at);
        let t = handle(&Keys::default(), &rope, at..at, key)?;
        let mut out: Vec<char> = clean.chars().collect();
        let mut edits = t.edits.clone();
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, s) in edits {
            out.splice(r, s.chars());
        }
        let mut s: String = out.into_iter().collect();
        let b = s.char_indices().nth(t.caret).map_or(s.len(), |(i, _)| i);
        s.insert(b, '‸');
        Some(s)
    }

    #[test]
    fn enter_continues_lists() {
        assert_eq!(press("- one‸\n", Key::Enter).unwrap(), "- one\n- ‸\n");
        assert_eq!(press("  * a‸", Key::Enter).unwrap(), "  * a\n  * ‸");
        assert_eq!(
            press("- [x] done‸", Key::Enter).unwrap(),
            "- [x] done\n- [ ] ‸"
        );
        // Numbered, renumbering those after.
        assert_eq!(
            press("1. a‸\n2. b\n3. c\n", Key::Enter).unwrap(),
            "1. a\n2. ‸\n3. b\n4. c\n"
        );
        // Split in the middle.
        assert_eq!(press("- ab‸ cd", Key::Enter).unwrap(), "- ab\n- ‸cd");
        // An empty item ends the list.
        assert_eq!(press("- a\n- ‸", Key::Enter).unwrap(), "- a\n‸");
        // A quote goes on.
        assert_eq!(press("> quoted‸", Key::Enter).unwrap(), "> quoted\n> ‸");
        // Not in code.
        assert_eq!(press("```\n- a‸\n```", Key::Enter), None);
        // Plain text: the usual.
        assert_eq!(press("text‸", Key::Enter), None);
    }

    #[test]
    fn typing_in_an_empty_table() {
        let t = "# G\n| ‸    |     |\n|-----|-----|\n|     |     |\n";
        assert_eq!(
            press(t, Key::Char('N')).unwrap(),
            "# G\n| N‸   |     |\n|-----|-----|\n|     |     |\n"
        );
    }

    #[test]
    fn typing_a_header_row() {
        let mut t =
            "# G\n| ‸    |     |     |\n|-----|-----|-----|\n|     |     |     |\n".to_string();
        for k in "Name"
            .chars()
            .map(Key::Char)
            .chain([Key::Tab])
            .chain("Value".chars().map(Key::Char))
        {
            t = press(&t, k).unwrap();
        }
        assert_eq!(
            t,
            "# G\n| Name | Value‸ |     |\n|------|-------|-----|\n|      |       |     |\n"
        );
    }

    #[test]
    fn wraps_on_typing() {
        let keys = Keys {
            wrap_at: Some(12),
            ..Keys::default()
        };
        let rope = Rope::from_str("- one two thre");
        let at = rope.len_chars();
        let t = handle(&keys, &rope, at..at, Key::Char('e')).unwrap();
        let mut s: Vec<char> = "- one two thre".chars().collect();
        let mut e = t.edits.clone();
        e.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, x) in e {
            s.splice(r, x.chars());
        }
        assert_eq!(s.into_iter().collect::<String>(), "- one two\n  three");
        assert_eq!(t.caret, "- one two\n  three".chars().count());
    }

    #[test]
    fn backspace_takes_the_bullet_off() {
        assert_eq!(press("- ‸text", Key::Backspace).unwrap(), "‸text");
        assert_eq!(
            press("1. a\n2. ‸b\n3. c", Key::Backspace).unwrap(),
            "1. a\n‸b\n2. c"
        );
        assert_eq!(press("- te‸xt", Key::Backspace), None);
    }

    #[test]
    fn tab_nests_items() {
        assert_eq!(press("- a\n- ‸b", Key::Tab).unwrap(), "- a\n  - ‸b");
        assert_eq!(press("1. a\n2. ‸b", Key::Tab).unwrap(), "1. a\n   1. ‸b");
        assert_eq!(press("- a\n  - ‸b", Key::BackTab).unwrap(), "- a\n- ‸b");
        // The first item has nothing to go under.
        assert_eq!(press("- ‸a", Key::Tab), None);
        // Under a task's text, which its box is part of.
        assert_eq!(
            press("- [ ] a\n- [ ] ‸b", Key::Tab).unwrap(),
            "- [ ] a\n  - [ ] ‸b"
        );
    }

    #[test]
    fn tables_line_up_and_move_between_cells() {
        let t = "| a | b |\n|---|---|\n| 1‸ | 2 |\n";
        assert_eq!(
            press(t, Key::Char('0')).unwrap(),
            "| a   | b   |\n|-----|-----|\n| 10‸  | 2   |\n"
        );
        assert_eq!(
            press(t, Key::Tab).unwrap(),
            "| a   | b   |\n|-----|-----|\n| 1   | ‸2   |\n"
        );
        // ⇧Tab from the first data cell to the header's last.
        let t2 = "| a   | b   |\n|-----|-----|\n| ‸1   | 2   |\n";
        assert_eq!(
            press(t2, Key::BackTab).unwrap(),
            "| a   | b   |\n|-----|-----|\n| 1   | 2   |\n"
                .replace("| b   |\n|---", "| ‸b   |\n|---")
        );
        // Tab in the last cell: a new row.
        let t3 = "| a   | b   |\n|-----|-----|\n| 1   | 2‸   |\n";
        assert_eq!(
            press(t3, Key::Tab).unwrap(),
            "| a   | b   |\n|-----|-----|\n| 1   | 2   |\n| ‸    |     |\n"
        );
        // ⇧Enter: a row under this one.
        assert_eq!(
            press(
                "| a   | b   |\n|-----|-----|\n| 1‸   | 2   |\n| 3   | 4   |\n",
                Key::ShiftEnter
            )
            .unwrap(),
            "| a   | b   |\n|-----|-----|\n| 1   | 2   |\n| ‸    |     |\n| 3   | 4   |\n"
        );
        // Enter inside a cell: a line break the table keeps.
        assert_eq!(
            press("| a | b |\n|---|---|\n| x‸y | 2 |\n", Key::Enter).unwrap(),
            "| a       | b   |\n|---------|-----|\n| x<br/>‸y | 2   |\n"
        );
    }
}
