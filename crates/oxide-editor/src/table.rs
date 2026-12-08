//! Tables in the text (D-1092), as IntelliJ's Markdown tables: cells and
//! their separators lined up in the view without changing the text
//! ("Align table cells visually"), and markers over the columns and
//! before the rows ("Table inlays") whose clicks the owner turns into
//! menus.
//!
//! A language finds its tables ([`TableFinder`], given the whole text on
//! each version) and says where each row's cells are; the editor works
//! out the rest here: every column as wide as its widest cell, each short
//! cell padded by its column's alignment (a delimiter row with its own
//! dashes), a row marker's room before each row, and each column's
//! marker over the first row.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ropey::Rope;

use crate::inlay::Insert;

/// Where a short cell's padding goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// A cell: its room (chars from its line's start, between its pipes or
/// the row's edges, its spaces included) and its column's alignment.
#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub room: Range<usize>,
    pub align: CellAlign,
}

/// A row: its cells, and whether it's a delimiter row (`|---|:-:|`:
/// padded with dashes, and no marker).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
    pub rule: bool,
}

/// A table: its first line, and its rows (one a line from there).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextTable {
    pub first_line: usize,
    pub rows: Vec<TableRow>,
}

/// A language's tables in a text.
pub type TableFinder = Arc<dyn Fn(&Rope) -> Vec<TextTable> + Send + Sync>;

/// What's shown of tables: cells lined up, markers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableOptions {
    pub align: bool,
    pub markers: bool,
}

/// A marker: a column's (over the first row) or a row's (before it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableMarker {
    Column(usize),
    Row(usize),
}

/// A marker clicked: its table (by first line), which, where it is
/// (window px: the bar's piece, for its toolbar), where to put the caret
/// for the owner's actions (the first cell's text it stands for, chars),
/// and whether it was a double click (IntelliJ's: select the column's or
/// row's cells, not the toolbar).
#[derive(Clone, Debug, PartialEq)]
pub struct TableClick {
    pub first_line: usize,
    pub marker: TableMarker,
    pub anchor: oxide_render::Rect,
    pub caret: usize,
    pub double: bool,
}

/// Columns a row's marker takes (IntelliJ's is a 10 px inlay: a 6 px bar
/// and 2 px either side; a column of the text comes closest).
pub const HANDLE_COLS: usize = 1;

/// The bars' thickness (logical px), as IntelliJ's (`barSize`).
pub const BAR: f32 = 6.0;

/// The tables of one version, laid out.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub tables: Vec<TextTable>,
    /// Inserts by line: spacers and row markers' rooms.
    pub inserts: HashMap<usize, Vec<Insert>>,
    /// The most chars added to a line.
    pub extra: usize,
    /// The widest row as drawn (chars and what's added): soft wrap leaves
    /// tables whole, and scrolls this far.
    pub widest: usize,
    /// Each table's column markers (by first line): from its first row's
    /// pipe before each column to the one after it (chars).
    pub bars: HashMap<usize, Vec<Range<usize>>>,
    pub options: TableOptions,
    /// Each table's first line, rows, and a hash of its inserts and
    /// markers: what drawing it depends on.
    pub signature: std::rc::Rc<Vec<(usize, usize, u64)>>,
}

impl Laid {
    /// The table that `line` is in, and its row there.
    pub fn row_at(&self, line: usize) -> Option<(&TextTable, usize)> {
        let i = self
            .tables
            .partition_point(|t| t.first_line <= line)
            .checked_sub(1)?;
        let t = &self.tables[i];
        let r = line - t.first_line;
        (r < t.rows.len()).then_some((t, r))
    }

    /// Whether `line` has a row of column markers over it.
    pub fn has_bar(&self, line: usize) -> bool {
        self.options.markers && self.bars.contains_key(&line)
    }
}

/// `tables` in `rope` laid out with `options`.
pub fn lay_out(rope: &Rope, mut tables: Vec<TextTable>, options: TableOptions) -> Laid {
    tables.retain(|t| !t.rows.is_empty() && t.first_line + t.rows.len() <= rope.len_lines());
    tables.sort_by_key(|t| t.first_line);
    let mut laid = Laid {
        options,
        ..Laid::default()
    };
    for t in &tables {
        let n = t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        let widths: Vec<usize> = (0..n)
            .map(|k| {
                t.rows
                    .iter()
                    .filter_map(|r| r.cells.get(k))
                    .map(|c| c.room.len())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        for (r, row) in t.rows.iter().enumerate() {
            let line = t.first_line + r;
            let text = rope.line(line);
            let len = text
                .chars()
                .take_while(|c| *c != '\n' && *c != '\r')
                .count();
            let chars: Vec<char> = text.chars().take(len).collect();
            let byte = |col: usize| -> usize {
                chars[..col.min(chars.len())]
                    .iter()
                    .map(|c| c.len_utf8())
                    .sum()
            };
            let mut ins: Vec<Insert> = Vec::new();
            if options.markers {
                let lead = chars.iter().take_while(|c| c.is_whitespace()).count();
                ins.push(Insert {
                    byte: byte(lead),
                    text: " ".repeat(HANDLE_COLS),
                    before_next: true,
                    // The delimiter row's too: the bar runs down the
                    // whole table (only its markers are clicked).
                    handle: true,
                    ..Insert::default()
                });
            }
            if options.align {
                for (k, cell) in row.cells.iter().enumerate() {
                    let room = cell.room.start.min(len)..cell.room.end.min(len);
                    let pad = widths[k].saturating_sub(room.len());
                    if pad == 0 {
                        continue;
                    }
                    if row.rule {
                        // After its last dash, so `:-:` keeps its colons.
                        let at = (room.clone())
                            .rev()
                            .find(|&c| chars[c] == '-')
                            .map_or(room.end, |c| c + 1);
                        ins.push(Insert {
                            byte: byte(at),
                            text: "-".repeat(pad),
                            fill: true,
                            ..Insert::default()
                        });
                        continue;
                    }
                    let (before, after) = match cell.align {
                        CellAlign::Left => (0, pad),
                        CellAlign::Right => (pad, 0),
                        CellAlign::Center => (pad / 2, pad - pad / 2),
                    };
                    // The caret stays by the cell's text either side.
                    if before > 0 {
                        ins.push(Insert {
                            byte: byte(room.start),
                            text: " ".repeat(before),
                            before_next: true,
                            ..Insert::default()
                        });
                    }
                    if after > 0 {
                        ins.push(Insert {
                            byte: byte(room.end),
                            text: " ".repeat(after),
                            ..Insert::default()
                        });
                    }
                }
            }
            let added: usize = ins.iter().map(|i| i.text.chars().count()).sum();
            laid.widest = laid.widest.max(len + added);
            if !ins.is_empty() {
                laid.extra = laid.extra.max(added);
                laid.inserts.insert(line, ins);
            }
        }
        if options.markers
            && let Some(head) = t.rows.first()
        {
            let line: Vec<char> = rope
                .line(t.first_line)
                .chars()
                .take_while(|c| *c != '\n')
                .collect();
            let bars = head
                .cells
                .iter()
                .map(|c| {
                    let start = match c.room.start.checked_sub(1) {
                        Some(p) if line.get(p) == Some(&'|') => p,
                        _ => c.room.start,
                    };
                    start..c.room.end
                })
                .collect();
            laid.bars.insert(t.first_line, bars);
        }
    }
    let signature = tables
        .iter()
        .map(|t| {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            for l in t.first_line..t.first_line + t.rows.len() {
                if let Some(ins) = laid.inserts.get(&l) {
                    for i in ins {
                        (l, i.byte, &i.text, i.handle).hash(&mut h);
                    }
                }
            }
            laid.bars.get(&t.first_line).hash(&mut h);
            (t.first_line, t.rows.len(), h.finish())
        })
        .collect();
    laid.signature = std::rc::Rc::new(signature);
    laid.tables = tables;
    laid
}

/// Where cell `k` of `row`'s text starts (chars in the document): past
/// its leading spaces.
pub fn cell_text_start(rope: &Rope, line: usize, row: &TableRow, k: usize) -> usize {
    let start = rope.line_to_char(line);
    let Some(cell) = row.cells.get(k).or(row.cells.first()) else {
        return start;
    };
    let text = rope.line(line);
    let lead = text
        .chars()
        .skip(cell.room.start)
        .take(cell.room.len())
        .take_while(|c| *c == ' ')
        .count();
    // An empty cell: a space in, or its start.
    let lead = if lead == cell.room.len() {
        lead.min(1)
    } else {
        lead
    };
    start + cell.room.start + lead
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(a: usize, b: usize, align: CellAlign) -> TableCell {
        TableCell { room: a..b, align }
    }

    /// `| a | bbb |` over `|---|:-:|` over `| cc | d |`.
    fn sample() -> (Rope, TextTable) {
        let rope = Rope::from_str("| a | bbb |\n|---|:-:|\n| cc | d |\n");
        let l = CellAlign::Left;
        let c = CellAlign::Center;
        let t = TextTable {
            first_line: 0,
            rows: vec![
                TableRow {
                    cells: vec![cell(1, 4, l), cell(5, 10, c)],
                    rule: false,
                },
                TableRow {
                    cells: vec![cell(1, 4, l), cell(5, 8, c)],
                    rule: true,
                },
                TableRow {
                    cells: vec![cell(1, 5, l), cell(6, 9, c)],
                    rule: false,
                },
            ],
        };
        (rope, t)
    }

    fn shown(rope: &Rope, laid: &Laid, line: usize) -> String {
        let text = rope.line(line).to_string();
        let text = text.trim_end_matches('\n');
        crate::inlay::Display::new(text, laid.inserts.get(&line).cloned().unwrap_or_default()).text
    }

    #[test]
    fn cells_line_up_in_the_view() {
        let (rope, t) = sample();
        let options = TableOptions {
            align: true,
            markers: false,
        };
        let laid = lay_out(&rope, vec![t], options);
        assert_eq!(shown(&rope, &laid, 0), "| a  | bbb |");
        assert_eq!(shown(&rope, &laid, 1), "|----|:---:|");
        assert_eq!(shown(&rope, &laid, 2), "| cc |  d  |");
        assert!(laid.bars.is_empty(), "no markers");
    }

    #[test]
    fn markers_take_room_before_rows_and_sit_over_columns() {
        let (rope, t) = sample();
        let options = TableOptions {
            align: false,
            markers: true,
        };
        let laid = lay_out(&rope, vec![t], options);
        assert_eq!(shown(&rope, &laid, 0), " | a | bbb |");
        let handles = |l: usize| laid.inserts[&l].iter().filter(|i| i.handle).count();
        assert_eq!((handles(0), handles(1), handles(2)), (1, 1, 1));
        assert_eq!(laid.bars[&0], [0..4, 4..10]);
        assert!(laid.has_bar(0) && !laid.has_bar(1));
        assert_eq!(laid.row_at(2).map(|(_, r)| r), Some(2));
        assert_eq!(laid.row_at(3).map(|(_, r)| r), None);
    }

    #[test]
    fn a_cells_text_start() {
        let (rope, t) = sample();
        assert_eq!(cell_text_start(&rope, 2, &t.rows[2], 1), 22 + 7);
        assert_eq!(rope.char(22 + 7), 'd');
    }
}
