//! Lines hidden by collapsed folds (D-212), and the map between a text's
//! lines and the rows they show on: rows are lines with the hidden ones
//! left out. Lookups are binary searches, so thousands of folds (Collapse
//! All in a big file) stay cheap per drawn row.

/// The hidden lines: disjoint inclusive ranges, in order, each after a
/// visible line (the fold's first, which shows its placeholder).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folded {
    ranges: Vec<(usize, usize)>,
    /// Lines hidden before each range.
    before: Vec<usize>,
}

impl Folded {
    /// From hidden line ranges (inclusive) in any order; overlapping or
    /// touching ones merge (nested folds), empty or line-0 ones are left
    /// out (a fold's first line always shows).
    pub fn new(mut ranges: Vec<(usize, usize)>) -> Self {
        ranges.retain(|&(a, b)| a >= 1 && a <= b);
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (a, b) in ranges {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        let mut before = Vec::with_capacity(merged.len());
        let mut n = 0;
        for &(a, b) in &merged {
            before.push(n);
            n += b - a + 1;
        }
        Self {
            ranges: merged,
            before,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// The hidden ranges, in order.
    pub fn ranges(&self) -> &[(usize, usize)] {
        &self.ranges
    }

    /// How many lines are hidden.
    pub fn hidden_count(&self) -> usize {
        self.ranges
            .last()
            .map_or(0, |&(a, b)| self.before[self.before.len() - 1] + b - a + 1)
    }

    /// The hidden range `line` is in, if it's hidden.
    pub fn hidden(&self, line: usize) -> Option<(usize, usize)> {
        let i = self.ranges.partition_point(|&(a, _)| a <= line);
        let r = *self.ranges.get(i.checked_sub(1)?)?;
        (line <= r.1).then_some(r)
    }

    /// The row `line` shows on; a hidden line, its fold's first line's.
    pub fn row(&self, line: usize) -> usize {
        let i = self.ranges.partition_point(|&(a, _)| a <= line);
        let Some(k) = i.checked_sub(1) else {
            return line;
        };
        let (a, b) = self.ranges[k];
        if line <= b {
            a - 1 - self.before[k]
        } else {
            line - self.before[k] - (b - a + 1)
        }
    }

    /// The line shown on `row` (past the last, counting on).
    pub fn line(&self, row: usize) -> usize {
        // The ranges whose first hidden line comes after this row's line:
        // a range starting at line `a` follows row `a - 1 - before`.
        let (mut lo, mut hi) = (0, self.ranges.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.ranges[mid].0 - self.before[mid] <= row {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let i = lo;
        match i.checked_sub(1) {
            None => row,
            Some(k) => {
                let (a, b) = self.ranges[k];
                row + self.before[k] + (b - a + 1)
            }
        }
    }

    /// Rows for a text of `lines` lines.
    pub fn rows(&self, lines: usize) -> usize {
        lines.saturating_sub(self.hidden_count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_leave_hidden_lines_out() {
        // Lines 2-4 and 8-9 hidden (after lines 1 and 7).
        let f = Folded::new(vec![(8, 9), (2, 4)]);
        let rows: Vec<usize> = (0..12).map(|l| f.row(l)).collect();
        assert_eq!(rows, [0, 1, 1, 1, 1, 2, 3, 4, 4, 4, 5, 6]);
        let lines: Vec<usize> = (0..7).map(|r| f.line(r)).collect();
        assert_eq!(lines, [0, 1, 5, 6, 7, 10, 11]);
        assert_eq!(f.rows(12), 7);
        assert_eq!(f.hidden(3), Some((2, 4)));
        assert_eq!(f.hidden(5), None);
    }

    #[test]
    fn nested_and_touching_folds_merge() {
        let f = Folded::new(vec![(2, 10), (4, 6), (11, 12), (0, 3)]);
        assert_eq!(f.ranges(), [(2, 12)], "line 0 can't hide; the rest join");
        assert_eq!(f.line(2), 13);
        assert!(Folded::new(vec![]).is_empty());
        assert_eq!(Folded::default().row(7), 7);
    }
}
