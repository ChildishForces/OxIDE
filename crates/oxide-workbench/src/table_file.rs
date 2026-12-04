//! A file's table (D-387): a [`TableText`] as the table view's model. Its
//! header is the file's first row when the language says it is one;
//! without one, columns are titled "Column 1", "Column 2", …. Every change
//! bumps its version; the editor area writes it back to the file's text.

use std::ops::Range;

use oxide_ui::kit::widgets::TableModel;

use crate::language::TableText;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileTable {
    pub text: TableText,
    version: u64,
    /// The header as the user chose it (Use First Row as Header), kept
    /// through edits of the text over what the language guesses.
    chosen_header: Option<bool>,
    /// Records changed since the text was last written (S26), by their
    /// place in the file (the header first); `all`: more than cells
    /// changed (rows, columns, the header), the whole text written.
    dirty: std::collections::BTreeSet<usize>,
    all: bool,
}

impl FileTable {
    pub fn new(text: TableText) -> Self {
        Self {
            text,
            version: 1,
            chosen_header: None,
            dirty: Default::default(),
            all: false,
        }
    }

    /// The records changed since the last write, when only cells changed
    /// and the text's spans are known (S26): written in place then.
    pub fn take_dirty(&mut self) -> Option<Vec<usize>> {
        let all = std::mem::take(&mut self.all);
        let dirty: Vec<usize> = std::mem::take(&mut self.dirty).into_iter().collect();
        let records = self.text.rows.len() + usize::from(self.text.header.is_some());
        (!all && self.text.spans.len() == records).then_some(dirty)
    }

    /// Record `k` in file order (the header first).
    pub fn record(&self, k: usize) -> Option<&Vec<String>> {
        match (&self.text.header, k) {
            (Some(h), 0) => Some(h),
            (Some(_), k) => self.text.rows.get(k - 1),
            (None, k) => self.text.rows.get(k),
        }
    }

    /// Record `k` was written as `len` bytes in place: the spans after it
    /// move.
    pub fn rewrote(&mut self, k: usize, len: usize) {
        let Some(old) = self.text.spans.get(k).cloned() else {
            return;
        };
        let delta = len as isize - old.len() as isize;
        self.text.spans[k] = old.start..old.start + len;
        for s in &mut self.text.spans[k + 1..] {
            *s = (s.start as isize + delta) as usize..(s.end as isize + delta) as usize;
        }
    }

    /// The spans are no longer the text's (it was written whole).
    pub fn forget_spans(&mut self) {
        self.text.spans.clear();
    }

    fn offset(&self) -> usize {
        usize::from(self.text.header.is_some())
    }

    /// Replace the contents (the text was edited): a new version.
    pub fn replace(&mut self, text: TableText) {
        self.text = text;
        self.version += 1;
        self.dirty.clear();
        self.all = false;
        if let Some(h) = self.chosen_header {
            self.apply_header(h);
        }
    }

    /// The first row as the header, or the header back as the first row.
    pub fn set_has_header(&mut self, header: bool) {
        self.chosen_header = Some(header);
        self.apply_header(header);
    }

    fn apply_header(&mut self, header: bool) {
        match (header, self.text.header.is_some()) {
            (true, false) if !self.text.rows.is_empty() => {
                self.text.header = Some(self.text.rows.remove(0));
            }
            (false, true) => {
                let h = self.text.header.take().unwrap_or_default();
                self.text.rows.insert(0, h);
            }
            _ => return,
        }
        self.version += 1;
        self.all = true;
    }

    pub fn has_header(&self) -> bool {
        self.text.header.is_some()
    }

    fn width(&self) -> usize {
        self.text
            .header
            .iter()
            .chain(&self.text.rows)
            .map(Vec::len)
            .max()
            .unwrap_or(0)
    }

    fn pad_to(&mut self, cols: usize) {
        if let Some(h) = &mut self.text.header
            && h.len() < cols
        {
            let start = h.len();
            h.extend((start..cols).map(|c| format!("Column {}", c + 1)));
        }
        for r in &mut self.text.rows {
            if r.len() < cols {
                r.resize(cols, String::new());
            }
        }
    }
}

impl TableModel for FileTable {
    fn rows(&self) -> usize {
        self.text.rows.len()
    }

    fn columns(&self) -> usize {
        self.width()
    }

    fn header(&self, column: usize) -> String {
        match &self.text.header {
            Some(h) => h.get(column).cloned().unwrap_or_default(),
            None => format!("Column {}", column + 1),
        }
    }

    fn cell(&self, row: usize, column: usize) -> String {
        self.text
            .rows
            .get(row)
            .and_then(|r| r.get(column))
            .cloned()
            .unwrap_or_default()
    }

    fn set_cell(&mut self, row: usize, column: usize, text: &str) {
        let width = self.width();
        let cols = width.max(column + 1);
        // A row shorter than the others is only padded where it's edited
        // (the rest keep their text); a new column changes every row.
        if cols > width {
            self.pad_to(cols);
            self.all = true;
        }
        let k = row + self.offset();
        if let Some(r) = self.text.rows.get_mut(row) {
            if r.len() <= column {
                r.resize(column + 1, String::new());
            }
            r[column] = text.to_string();
            self.version += 1;
            self.dirty.insert(k);
        }
    }

    fn set_header(&mut self, column: usize, text: &str) {
        if let Some(h) = &mut self.text.header
            && let Some(c) = h.get_mut(column)
        {
            *c = text.to_string();
            self.version += 1;
            self.dirty.insert(0);
        }
    }

    fn insert_rows(&mut self, at: usize, count: usize) {
        let cols = self.width();
        let at = at.min(self.text.rows.len());
        for _ in 0..count {
            self.text.rows.insert(at, vec![String::new(); cols]);
        }
        // Comment lines stay before the records they were before.
        let k = at + self.offset();
        for (b, _) in &mut self.text.kept {
            if *b > k {
                *b += count;
            }
        }
        self.version += 1;
        self.all = true;
    }

    fn remove_rows(&mut self, rows: &[usize]) {
        let off = self.offset();
        for &r in rows.iter().rev() {
            if r < self.text.rows.len() {
                self.text.rows.remove(r);
                for (b, _) in &mut self.text.kept {
                    if *b > r + off {
                        *b -= 1;
                    }
                }
            }
        }
        self.version += 1;
        self.all = true;
    }

    fn insert_column(&mut self, at: usize, header: &str) {
        let cols = self.width();
        self.pad_to(cols);
        let at = at.min(cols);
        if let Some(h) = &mut self.text.header {
            h.insert(at, header.to_string());
        }
        for r in &mut self.text.rows {
            r.insert(at, String::new());
        }
        self.version += 1;
        self.all = true;
    }

    fn remove_column(&mut self, column: usize) {
        let cols = self.width();
        if column >= cols {
            return;
        }
        self.pad_to(cols);
        if let Some(h) = &mut self.text.header {
            h.remove(column);
        }
        for r in &mut self.text.rows {
            r.remove(column);
        }
        self.version += 1;
        self.all = true;
    }

    fn version(&self) -> u64 {
        self.version
    }
}

/// The setting holding files' table formats (S26): a line each, the
/// file's path in the project, a tab, its options.
pub const FORMATS_KEY: &str = "tables.formats";

/// A file's options among the setting's lines.
pub fn options_for(lines: &[String], rel: &str) -> String {
    lines
        .iter()
        .find_map(|l| {
            l.split_once('\t')
                .filter(|(p, _)| *p == rel)
                .map(|(_, o)| o.to_string())
        })
        .unwrap_or_default()
}

/// The lines with a file's options set (empty: removed).
pub fn with_options(lines: &[String], rel: &str, options: &str) -> Vec<String> {
    let mut out: Vec<String> = lines
        .iter()
        .filter(|l| l.split_once('\t').is_none_or(|(p, _)| p != rel))
        .cloned()
        .collect();
    if !options.is_empty() {
        out.push(format!("{rel}\t{options}"));
    }
    out
}

/// The smallest edit from `old` to `new`: the chars replaced (in `old`)
/// and what goes there, or `None` if they're the same. A table change is
/// one change to the text, so undo takes it back whole.
pub fn diff(old: &str, new: &str) -> Option<(Range<usize>, String)> {
    if old == new {
        return None;
    }
    // On bytes, kept to char boundaries (a 100 MB file's chars would be
    // 400 MB each, S26); then the range in chars.
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let max_end = a.len().min(b.len()) - start;
    let mut end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_end)
        .take_while(|(x, y)| x == y)
        .count();
    while !old.is_char_boundary(a.len() - end) || !new.is_char_boundary(b.len() - end) {
        end -= 1;
    }
    let cs = old[..start].chars().count();
    let ce = cs + old[start..a.len() - end].chars().count();
    Some((cs..ce, new[start..b.len() - end].to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> FileTable {
        FileTable::new(TableText {
            header: Some(vec!["name".into(), "age".into()]),
            rows: vec![vec!["Ada".into(), "36".into()], vec!["Grace".into()]],
            ..Default::default()
        })
    }

    #[test]
    fn a_ragged_file_reads_square() {
        let t = table();
        assert_eq!(t.columns(), 2);
        assert_eq!(t.cell(1, 1), "", "a short row's missing cell");
        let mut t = t;
        t.set_cell(1, 1, "85");
        assert_eq!(t.text.rows[1], ["Grace", "85"]);
    }

    #[test]
    fn the_header_moves_to_and_from_the_rows() {
        let mut t = table();
        let v = t.version();
        t.set_has_header(false);
        assert_eq!(t.header(0), "Column 1");
        assert_eq!(t.rows(), 3);
        assert!(t.version() > v);
        t.set_has_header(true);
        assert_eq!(t.header(1), "age");
        assert_eq!(t.rows(), 2);
    }

    #[test]
    fn columns_insert_and_remove_with_the_header() {
        let mut t = table();
        t.insert_column(1, "email");
        assert_eq!(t.text.header.as_ref().unwrap(), &["name", "email", "age"]);
        assert_eq!(t.text.rows[1], ["Grace", "", ""]);
        t.remove_column(0);
        assert_eq!(t.header(0), "email");
    }

    #[test]
    fn the_smallest_edit() {
        assert_eq!(diff("a,1\nb,2\n", "a,1\nb,3\n"), Some((6..7, "3".into())));
        assert_eq!(diff("x", "x"), None);
        assert_eq!(diff("ab", "aXb"), Some((1..1, "X".into())));
        assert_eq!(diff("aaa", "aa"), Some((2..3, String::new())));
        // In chars, not bytes.
        assert_eq!(diff("é,1\n", "é,2\n"), Some((2..3, "2".into())));
        assert_eq!(diff("aé", "aè"), Some((1..2, "è".into())));
    }
}
