//! A GFM table in a document's text (D-674, D-677): its rows and cells,
//! lined up (IntelliJ's Aligned style), and where a caret is in it.

use oxide_syntax::Rope;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// A table: where it starts, its text (its lines, without the last
/// newline), its rows' cells (trimmed; the delimiter row's are its
/// dashes), its columns' alignment, and which row is the delimiter.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub start_line: usize,
    pub text: String,
    pub rows: Vec<Vec<String>>,
    pub aligns: Vec<Align>,
    pub delimiter: usize,
    /// What every row is indented by (a table in a list).
    pub indent: String,
}

/// A row's cells: each one's text (trimmed), where that starts and
/// ends, and where the cell's room (between its pipes) starts and ends
/// (chars from the row's start). An empty cell's text starts a space in.
fn segments(line: &str) -> Vec<(String, usize, usize, usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut pipes = Vec::new();
    let mut code = false;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '`' => code = !code,
            '|' if !code => pipes.push(i),
            _ => {}
        }
        i += 1;
    }
    let lead = chars.iter().take_while(|c| c.is_whitespace()).count();
    let end = chars.len() - chars.iter().rev().take_while(|c| c.is_whitespace()).count();
    let mut a = lead;
    let mut ps = pipes.as_slice();
    if ps.first() == Some(&lead) {
        a = lead + 1;
        ps = &ps[1..];
    }
    let mut segs = Vec::new();
    for &p in ps {
        segs.push((a, p));
        a = p + 1;
    }
    if a < end {
        segs.push((a, end));
    }
    segs.into_iter()
        .map(|(a, b)| {
            let raw: String = chars[a..b].iter().collect();
            let content = raw.trim().to_string();
            let start = if content.is_empty() {
                a + 1.min(b - a)
            } else {
                a + raw.chars().take_while(|c| c.is_whitespace()).count()
            };
            let len = content.chars().count();
            (content, start, start + len, a, b)
        })
        .collect()
}

/// A row's cells and where each one's text starts and ends.
fn cells(line: &str) -> Vec<(String, usize, usize)> {
    segments(line)
        .into_iter()
        .map(|(t, s, e, ..)| (t, s, e))
        .collect()
}

/// Whether `line` is a delimiter row (`|---|:--:|`).
fn is_delimiter(line: &str) -> bool {
    let c = cells(line);
    !c.is_empty()
        && line.contains('-')
        && c.iter().all(|(t, ..)| {
            let t = t.trim();
            let core = t.trim_start_matches(':').trim_end_matches(':');
            !core.is_empty() && core.chars().all(|x| x == '-')
        })
}

fn align_of(cell: &str) -> Align {
    match (cell.starts_with(':'), cell.ends_with(':')) {
        (true, true) => Align::Center,
        (true, false) => Align::Left,
        (false, true) => Align::Right,
        _ => Align::None,
    }
}

impl Table {
    /// The table around document line `line`, if it's in one.
    pub fn at(rope: &Rope, line: usize) -> Option<Table> {
        let row = |l: usize| -> Option<String> {
            let t = rope.line(l).to_string();
            let t = t.trim_end_matches(['\n', '\r']).to_string();
            (t.contains('|') && !t.trim().is_empty()).then_some(t)
        };
        row(line)?;
        let mut first = line;
        while first > 0 && row(first - 1).is_some() {
            first -= 1;
        }
        let mut last = line;
        while last + 1 < rope.len_lines() && row(last + 1).is_some() {
            last += 1;
        }
        let lines: Vec<String> = (first..=last).filter_map(row).collect();
        // A header row, then its delimiter: the table starts there.
        let d = lines.iter().position(|l| is_delimiter(l))?;
        if d == 0 {
            return None;
        }
        let start = first + d - 1;
        if line < start {
            return None;
        }
        let text = lines[d - 1..].join("\n");
        Table::parse(&text, start)
    }

    /// `text` (a table's lines) read, starting at document line
    /// `start_line`.
    pub fn parse(text: &str, start_line: usize) -> Option<Table> {
        let lines: Vec<&str> = text.split('\n').collect();
        if lines.len() < 2 || !is_delimiter(lines[1]) {
            return None;
        }
        let indent: String = lines[0].chars().take_while(|c| *c == ' ').collect();
        let rows: Vec<Vec<String>> = lines
            .iter()
            .map(|l| cells(l).into_iter().map(|(t, ..)| t).collect())
            .collect();
        let aligns = rows[1].iter().map(|c| align_of(c)).collect();
        Some(Table {
            start_line,
            text: text.to_string(),
            rows,
            aligns,
            delimiter: 1,
            indent,
        })
    }

    pub fn columns(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }

    /// Its first char in the document.
    pub fn start_char(&self, rope: &Rope) -> usize {
        rope.line_to_char(self.start_line)
    }

    /// The document char where row `row` ends.
    pub fn row_end_char(&self, rope: &Rope, row: usize) -> usize {
        let l = self.start_line + row;
        let t = rope.line(l).to_string();
        rope.line_to_char(l) + t.trim_end_matches(['\n', '\r']).chars().count()
    }

    /// Where char `at` of the document is: row, cell, and how far into
    /// the cell's text (clamped to it).
    pub fn position(&self, rope: &Rope, at: usize) -> Option<(usize, usize, usize)> {
        self.position_in(at.checked_sub(self.start_char(rope))?)
    }

    /// Where char `at` of the table's own text is.
    pub fn position_in(&self, at: usize) -> Option<(usize, usize, usize)> {
        let mut start = 0;
        for (r, line) in self.text.split('\n').enumerate() {
            let len = line.chars().count();
            if at <= start + len {
                let col = at - start;
                let segs = segments(line);
                if segs.is_empty() {
                    return Some((r, 0, 0));
                }
                let k = segs
                    .iter()
                    .position(|(.., a, b)| *a <= col && col <= *b)
                    .unwrap_or(if col < segs[0].3 { 0 } else { segs.len() - 1 });
                let (_, s, e, ..) = segs[k];
                return Some((r, k, col.saturating_sub(s).min(e - s)));
            }
            start += len + 1;
        }
        None
    }

    /// Each column's width: its widest cell, at least 3.
    fn widths(&self) -> Vec<usize> {
        let n = self.columns();
        (0..n)
            .map(|c| {
                self.rows
                    .iter()
                    .enumerate()
                    .filter(|(r, _)| *r != self.delimiter)
                    .filter_map(|(_, row)| row.get(c))
                    .map(|t| t.chars().count())
                    .max()
                    .unwrap_or(0)
                    .max(3)
            })
            .collect()
    }

    /// Lined up (IntelliJ's Aligned table style): a space either side of
    /// each cell, padded to its column's width by its alignment.
    pub fn formatted(&self) -> Table {
        let widths = self.widths();
        let n = widths.len();
        let mut lines = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            let mut line = self.indent.clone();
            line.push('|');
            for (c, w) in widths.iter().enumerate() {
                let align = self.aligns.get(c).copied().unwrap_or(Align::None);
                if r == self.delimiter {
                    let dashes = match align {
                        Align::Left => format!(":{}", "-".repeat(w + 1)),
                        Align::Right => format!("{}:", "-".repeat(w + 1)),
                        Align::Center => format!(":{}:", "-".repeat(*w)),
                        Align::None => "-".repeat(w + 2),
                    };
                    line.push_str(&dashes);
                } else {
                    let t = row.get(c).map_or("", String::as_str);
                    let pad = w - t.chars().count().min(*w);
                    let (l, rr) = match align {
                        Align::Right => (pad, 0),
                        Align::Center => (pad / 2, pad - pad / 2),
                        _ => (0, pad),
                    };
                    line.push(' ');
                    line.push_str(&" ".repeat(l));
                    line.push_str(t);
                    line.push_str(&" ".repeat(rr));
                    line.push(' ');
                }
                line.push('|');
            }
            let _ = n;
            lines.push(line);
        }
        let mut rows = self.rows.clone();
        for row in &mut rows {
            row.resize(n, String::new());
        }
        if let Some(d) = rows.get_mut(self.delimiter) {
            *d = cells(&lines[self.delimiter])
                .into_iter()
                .map(|(t, ..)| t)
                .collect();
        }
        Table {
            start_line: self.start_line,
            text: lines.join("\n"),
            rows,
            aligns: self.aligns.clone(),
            delimiter: self.delimiter,
            indent: self.indent.clone(),
        }
    }

    /// Where cell (`row`, `cell`)'s text starts in the table's text.
    pub fn cell_start(&self, row: usize, cell: usize) -> usize {
        let mut start = 0;
        for (r, line) in self.text.split('\n').enumerate() {
            if r == row {
                let cs = cells(line);
                return start
                    + cs.get(cell)
                        .or(cs.last())
                        .map_or(line.chars().count(), |c| {
                            // A padded cell's text, or (empty) just inside it.
                            c.1
                        });
            }
            start += line.chars().count() + 1;
        }
        start
    }

    /// How long cell (`row`, `cell`)'s text is.
    pub fn cell_len(&self, row: usize, cell: usize) -> usize {
        self.rows
            .get(row)
            .and_then(|r| r.get(cell))
            .map_or(0, |t| t.chars().count())
    }

    /// An empty row inserted at index `at` (its text made again).
    pub fn insert_row(&mut self, at: usize) {
        let n = self.columns();
        let at = at.clamp(self.delimiter + 1, self.rows.len());
        self.rows.insert(at, vec![String::new(); n]);
        self.rebuild();
    }

    /// The text made again from the cells, each padded as little as it
    /// can be (one space either side).
    pub fn rebuild(&mut self) {
        let lines: Vec<String> = self
            .rows
            .iter()
            .map(|row| {
                let mut l = self.indent.clone();
                l.push('|');
                for c in row {
                    l.push(' ');
                    l.push_str(c);
                    l.push_str(" |");
                }
                l
            })
            .collect();
        self.text = lines.join("\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_lines_up() {
        let t = Table::parse("| Key | Default |\n|:--|--:|\n| `a|b` | 3000 |\nx | y", 0).unwrap();
        assert_eq!(t.rows[2], ["`a|b`", "3000"]);
        assert_eq!(t.rows[3], ["x", "y"]);
        assert_eq!(t.aligns, [Align::Left, Align::Right]);
        assert_eq!(
            t.formatted().text,
            "| Key   | Default |\n|:------|--------:|\n| `a|b` |    3000 |\n| x     |       y |"
        );
    }

    #[test]
    fn positions() {
        let t = Table::parse("| ab | c |\n|---|---|\n| 1 | 22 |", 0).unwrap();
        assert_eq!(t.position_in(3), Some((0, 0, 1)));
        assert_eq!(t.position_in(7), Some((0, 1, 0)));
        assert_eq!(t.cell_start(2, 1), 27);
        assert_eq!(&t.text[27..29], "22");
    }

    #[test]
    fn finds_the_table_around_a_line() {
        let rope = Rope::from_str("Text\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter | not\n");
        let t = Table::at(&rope, 4).unwrap();
        assert_eq!(t.start_line, 2);
        assert_eq!(t.rows.len(), 3);
        assert!(Table::at(&rope, 0).is_none());
        assert!(Table::at(&rope, 6).is_none());
    }
}
