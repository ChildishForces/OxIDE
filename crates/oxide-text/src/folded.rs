//! The map between a text's lines and the rows they show on (D-212,
//! D-215). A collapsed fold keeps its first line and hides the lines
//! after it; a rendered doc comment hides its lines too and shows its
//! rendering instead, on as many rows as that takes. Both are an entry: a
//! line that takes `1 + extra` rows and hides the `hide` lines after it.
//! Lookups are binary searches, so thousands of entries (Collapse All in
//! a big file) stay cheap per drawn row.

/// A line shown on `1 + extra` rows that hides the `hide` lines after it.
/// `opaque`: its lines aren't text to edit (a rendered doc comment), so
/// carets go round it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub line: usize,
    pub hide: usize,
    pub extra: usize,
    pub opaque: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folded {
    /// In order, none inside another.
    regions: Vec<Region>,
    /// Rows minus lines, before each region (`extra - hide` summed).
    before: Vec<isize>,
}

impl Folded {
    /// From hidden line ranges (inclusive), each after a visible line (a
    /// fold's first, which shows its placeholder): folds.
    pub fn new(ranges: Vec<(usize, usize)>) -> Self {
        Self::from_regions(
            ranges
                .into_iter()
                .filter(|&(a, b)| a >= 1 && a <= b)
                .map(|(a, b)| Region {
                    line: a - 1,
                    hide: b - a + 1,
                    extra: 0,
                    opaque: false,
                })
                .collect(),
        )
    }

    /// From regions in any order. One that starts inside another (a fold
    /// in a fold, or one starting on the line another ends on) merges into
    /// it, hiding through the later end.
    pub fn from_regions(mut regions: Vec<Region>) -> Self {
        regions.sort_by_key(|r| (r.line, std::cmp::Reverse(r.hide)));
        let mut merged: Vec<Region> = Vec::with_capacity(regions.len());
        for r in regions {
            match merged.last_mut() {
                Some(last) if r.line <= last.line + last.hide => {
                    last.hide = last.hide.max(r.line + r.hide - last.line);
                }
                _ => merged.push(r),
            }
        }
        let mut before = Vec::with_capacity(merged.len());
        let mut d = 0isize;
        for r in &merged {
            before.push(d);
            d += r.extra as isize - r.hide as isize;
        }
        Self {
            regions: merged,
            before,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// The hidden line ranges (inclusive), in order.
    pub fn ranges(&self) -> Vec<(usize, usize)> {
        self.regions
            .iter()
            .filter(|r| r.hide > 0)
            .map(|r| (r.line + 1, r.line + r.hide))
            .collect()
    }

    /// The last region starting at or before `line`.
    fn at(&self, line: usize) -> Option<usize> {
        self.regions
            .partition_point(|r| r.line <= line)
            .checked_sub(1)
    }

    fn total(&self) -> isize {
        match self.regions.last() {
            Some(r) => self.before[self.before.len() - 1] + r.extra as isize - r.hide as isize,
            None => 0,
        }
    }

    /// The hidden range `line` is in, if it's hidden.
    pub fn hidden(&self, line: usize) -> Option<(usize, usize)> {
        let r = self.regions[self.at(line)?];
        (line > r.line && line <= r.line + r.hide).then_some((r.line + 1, r.line + r.hide))
    }

    /// The lines of the opaque region `line` is in (its first through its
    /// last hidden), if it is.
    pub fn opaque(&self, line: usize) -> Option<(usize, usize)> {
        let r = self.regions[self.at(line)?];
        (r.opaque && line <= r.line + r.hide).then_some((r.line, r.line + r.hide))
    }

    /// The row `line` shows on (its first, for a region's line); a hidden
    /// line, its region's.
    pub fn row(&self, line: usize) -> usize {
        let Some(k) = self.at(line) else {
            return line;
        };
        let r = self.regions[k];
        let d = self.before[k];
        let row = if line <= r.line + r.hide {
            r.line as isize + d
        } else {
            line as isize + d + r.extra as isize - r.hide as isize
        };
        row.max(0) as usize
    }

    /// The line shown on `row`, and which of its rows it is (past the
    /// last, counting on).
    pub fn locate(&self, row: usize) -> (usize, usize) {
        let start = |k: usize| self.regions[k].line as isize + self.before[k];
        let (mut lo, mut hi) = (0, self.regions.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if start(mid) <= row as isize {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let Some(k) = lo.checked_sub(1) else {
            return (row, 0);
        };
        let r = self.regions[k];
        let sub = row as isize - start(k);
        if sub <= r.extra as isize {
            (r.line, sub as usize)
        } else {
            let line = row as isize - (self.before[k] + r.extra as isize - r.hide as isize);
            (line.max(0) as usize, 0)
        }
    }

    /// The line shown on `row`.
    pub fn line(&self, row: usize) -> usize {
        self.locate(row).0
    }

    /// Rows for a text of `lines` lines.
    pub fn rows(&self, lines: usize) -> usize {
        (lines as isize + self.total()).max(0) as usize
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

    #[test]
    fn a_rendered_region_takes_its_own_rows() {
        // Lines 2-5 (a doc comment) shown as 2 rendered rows; a fold
        // hiding 9-10 after line 8.
        let f = Folded::from_regions(vec![
            Region {
                line: 2,
                hide: 3,
                extra: 1,
                opaque: true,
            },
            Region {
                line: 8,
                hide: 2,
                extra: 0,
                opaque: false,
            },
        ]);
        let rows: Vec<usize> = (0..12).map(|l| f.row(l)).collect();
        assert_eq!(rows, [0, 1, 2, 2, 2, 2, 4, 5, 6, 6, 6, 7]);
        let at: Vec<(usize, usize)> = (0..8).map(|r| f.locate(r)).collect();
        assert_eq!(
            at,
            [
                (0, 0),
                (1, 0),
                (2, 0),
                (2, 1),
                (6, 0),
                (7, 0),
                (8, 0),
                (11, 0)
            ]
        );
        assert_eq!(f.rows(12), 8);
        assert_eq!(f.opaque(4), Some((2, 5)));
        assert_eq!(f.opaque(8), None, "a fold isn't opaque");
        assert_eq!(f.hidden(2), None, "its first line is shown (rendered)");
    }
}
