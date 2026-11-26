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
}

impl FileTable {
    pub fn new(text: TableText) -> Self {
        Self {
            text,
            version: 1,
            chosen_header: None,
        }
    }

    /// Replace the contents (the text was edited): a new version.
    pub fn replace(&mut self, text: TableText) {
        self.text = text;
        self.version += 1;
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
        let cols = self.width().max(column + 1);
        self.pad_to(cols);
        if let Some(r) = self.text.rows.get_mut(row) {
            r[column] = text.to_string();
            self.version += 1;
        }
    }

    fn set_header(&mut self, column: usize, text: &str) {
        if let Some(h) = &mut self.text.header
            && let Some(c) = h.get_mut(column)
        {
            *c = text.to_string();
            self.version += 1;
        }
    }

    fn insert_rows(&mut self, at: usize, count: usize) {
        let cols = self.width();
        let at = at.min(self.text.rows.len());
        for _ in 0..count {
            self.text.rows.insert(at, vec![String::new(); cols]);
        }
        self.version += 1;
    }

    fn remove_rows(&mut self, rows: &[usize]) {
        for &r in rows.iter().rev() {
            if r < self.text.rows.len() {
                self.text.rows.remove(r);
            }
        }
        self.version += 1;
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
    }

    fn version(&self) -> u64 {
        self.version
    }
}

/// The smallest edit from `old` to `new`: the chars replaced (in `old`)
/// and what goes there, or `None` if they're the same. A table change is
/// one change to the text, so undo takes it back whole.
pub fn diff(old: &str, new: &str) -> Option<(Range<usize>, String)> {
    if old == new {
        return None;
    }
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max_end = a.len().min(b.len()) - start;
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_end)
        .take_while(|(x, y)| x == y)
        .count();
    Some((
        start..a.len() - end,
        b[start..b.len() - end].iter().collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> FileTable {
        FileTable::new(TableText {
            header: Some(vec!["name".into(), "age".into()]),
            rows: vec![vec!["Ada".into(), "36".into()], vec!["Grace".into()]],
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
    }
}
