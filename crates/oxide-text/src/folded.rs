//! The map between a text's lines and the rows they show on (D-212,
//! D-215). A collapsed fold keeps its first line and hides the lines
//! after it; a rendered doc comment hides its lines too and shows its
//! rendering instead, on as many rows as that takes. Both are an entry: a
//! line that takes `1 + extra` rows and hides the `hide` lines after it.
//! A line can also have rows of its own before its text (`above`): hints
//! shown over a declaration (D-481), rows no caret goes to.
//! Lookups are binary searches, so thousands of entries (Collapse All in
//! a big file) stay cheap per drawn row.

/// A line shown on `1 + extra` rows that hides the `hide` lines after it.
/// `opaque`: its lines aren't text to edit (a rendered doc comment), so
/// carets go round it. `above`: rows before its text, for hints over it
/// (D-481); its row (`Folded::row`) is still its text's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub line: usize,
    pub hide: usize,
    pub extra: usize,
    pub opaque: bool,
    pub above: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folded {
    /// In order, none inside another.
    regions: Vec<Region>,
    /// Rows minus lines, before each region (`extra - hide` summed).
    before: Vec<isize>,
    /// Soft wrap's breaks, when on (D-217): its wrapped lines are regions
    /// too (a row per break), and moves go by their rows.
    wrap: Option<std::rc::Rc<WrapMap>>,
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
                    ..Region::default()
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
                    // A fold's first line that wraps keeps its rows.
                    if r.line == last.line && !last.opaque && !r.opaque {
                        last.extra = last.extra.max(r.extra);
                    }
                    // Hints over a line stay with it (a hidden line's go).
                    if r.line == last.line {
                        last.above = last.above.max(r.above);
                    }
                    last.hide = last.hide.max(r.line + r.hide - last.line);
                }
                _ => merged.push(r),
            }
        }
        let mut before = Vec::with_capacity(merged.len());
        let mut d = 0isize;
        for r in &merged {
            before.push(d);
            d += r.above as isize + r.extra as isize - r.hide as isize;
        }
        Self {
            regions: merged,
            before,
            wrap: None,
        }
    }

    /// With soft wrap's breaks (the caller adds its wrapped lines as
    /// regions).
    pub fn with_wrap(mut self, wrap: std::rc::Rc<WrapMap>) -> Self {
        self.wrap = Some(wrap);
        self
    }

    /// Soft wrap's breaks, if it's on.
    pub fn wrap(&self) -> Option<&WrapMap> {
        self.wrap.as_deref()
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
            Some(r) => {
                self.before[self.before.len() - 1] + r.above as isize + r.extra as isize
                    - r.hide as isize
            }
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
            r.line as isize + d + r.above as isize
        } else {
            line as isize + d + r.above as isize + r.extra as isize - r.hide as isize
        };
        row.max(0) as usize
    }

    /// The line whose hint row `row` is (D-481), and which of its rows
    /// above it (0 the first) and how many it has.
    pub fn hint_at(&self, row: usize) -> Option<(usize, usize, usize)> {
        let k = self.region_at_row(row)?;
        let r = self.regions[k];
        let sub = row as isize - (r.line as isize + self.before[k]);
        (sub >= 0 && (sub as usize) < r.above).then_some((r.line, sub as usize, r.above))
    }

    /// How many hint rows `line` has over it (D-481).
    pub fn above(&self, line: usize) -> usize {
        match self.at(line) {
            Some(k) if self.regions[k].line == line => self.regions[k].above,
            _ => 0,
        }
    }

    /// The last region whose first row (its hints', if any) is at or
    /// before `row`.
    fn region_at_row(&self, row: usize) -> Option<usize> {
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
        lo.checked_sub(1)
    }

    /// The line shown on `row`, and which of its rows it is (past the
    /// last, counting on). A hint row (`hint_at`) answers its line's first
    /// row: ask `hint_at` first where they differ.
    pub fn locate(&self, row: usize) -> (usize, usize) {
        let Some(k) = self.region_at_row(row) else {
            return (row, 0);
        };
        let r = self.regions[k];
        let sub = row as isize - (r.line as isize + self.before[k]) - r.above as isize;
        if sub < 0 {
            (r.line, 0)
        } else if sub <= r.extra as isize {
            (r.line, sub as usize)
        } else {
            let line = row as isize
                - (self.before[k] + r.above as isize + r.extra as isize - r.hide as isize);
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
                above: 0,
            },
            Region {
                line: 8,
                hide: 2,
                extra: 0,
                opaque: false,
                above: 0,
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

    /// Hint rows over lines (D-481): before their line's text, its row
    /// still its text's; with a fold and a wrapped line; a hidden line's
    /// hints go with it.
    #[test]
    fn hint_rows_come_before_their_line() {
        let f = Folded::from_regions(vec![
            Region {
                line: 0,
                above: 1,
                ..Region::default()
            },
            // Line 3 wraps onto a second row and has a hint over it.
            Region {
                line: 3,
                extra: 1,
                ..Region::default()
            },
            Region {
                line: 3,
                above: 1,
                ..Region::default()
            },
            // A fold hiding 6-7 after line 5; a hint over hidden line 7.
            Region {
                line: 5,
                hide: 2,
                ..Region::default()
            },
            Region {
                line: 7,
                above: 1,
                ..Region::default()
            },
            Region {
                line: 9,
                above: 2,
                ..Region::default()
            },
        ]);
        let rows: Vec<usize> = (0..11).map(|l| f.row(l)).collect();
        // Row 0 the hint, 1 line 0, 2-3 lines 1-2, 4 hint, 5-6 line 3,
        // 7 line 4, 8 line 5 (6-7 hidden), 9 line 8, 10-11 hints, 12 line
        // 9, 13 line 10.
        assert_eq!(rows, [1, 2, 3, 5, 7, 8, 8, 8, 9, 12, 13]);
        let at: Vec<(usize, usize)> = (0..14).map(|r| f.locate(r)).collect();
        assert_eq!(
            at,
            [
                (0, 0),
                (0, 0),
                (1, 0),
                (2, 0),
                (3, 0),
                (3, 0),
                (3, 1),
                (4, 0),
                (5, 0),
                (8, 0),
                (9, 0),
                (9, 0),
                (9, 0),
                (10, 0)
            ]
        );
        let hints: Vec<Option<(usize, usize, usize)>> = (0..14).map(|r| f.hint_at(r)).collect();
        assert_eq!(hints[0], Some((0, 0, 1)));
        assert_eq!(hints[4], Some((3, 0, 1)));
        assert_eq!((hints[10], hints[11]), (Some((9, 0, 2)), Some((9, 1, 2))));
        let rows_with: Vec<usize> = (0..14).filter(|&r| hints[r].is_some()).collect();
        assert_eq!(rows_with, [0, 4, 10, 11]);
        assert_eq!(f.rows(11), 14);
        assert_eq!((f.above(3), f.above(7), f.above(4)), (1, 0, 0));
    }
}

/// Soft wrap (D-217): where each line breaks into rows for a width, and
/// how far its later rows are indented.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WrapMap {
    /// The width (columns) it was made for.
    pub cols: usize,
    /// Per line: the continuation indent (columns) and the char columns
    /// where its second, third… rows start (empty: one row).
    lines: Vec<(u32, Vec<u32>)>,
}

impl WrapMap {
    /// Wrap every line of `line(i)` for `i < count`, only scanning those
    /// `long(i)` says may be longer than `cols`.
    pub fn new(
        cols: usize,
        count: usize,
        long: impl Fn(usize) -> bool,
        line: impl Fn(usize) -> String,
        tab: usize,
    ) -> Self {
        let lines = (0..count)
            .map(|i| {
                if long(i) {
                    wrap_line(&line(i), cols, tab)
                } else {
                    (0, Vec::new())
                }
            })
            .collect();
        Self { cols, lines }
    }

    /// Lines `old` (before an edit) are now `new` of the text: wrap those
    /// again.
    pub fn replace(
        &mut self,
        old: std::ops::Range<usize>,
        new: std::ops::Range<usize>,
        long: impl Fn(usize) -> bool,
        line: impl Fn(usize) -> String,
        tab: usize,
    ) {
        let old = old.start.min(self.lines.len())..old.end.min(self.lines.len());
        let fresh: Vec<(u32, Vec<u32>)> = new
            .map(|i| {
                if long(i) {
                    wrap_line(&line(i), self.cols, tab)
                } else {
                    (0, Vec::new())
                }
            })
            .collect();
        self.lines.splice(old, fresh);
    }

    /// Lines `lines` wrapped again, with `extra(i)`: columns drawn before
    /// char columns of line `i` that aren't in its text (a table's
    /// spacers, D-1092).
    pub fn rewrap_with(
        &mut self,
        lines: std::ops::Range<usize>,
        line: impl Fn(usize) -> String,
        extra: impl Fn(usize) -> Vec<(usize, usize)>,
        tab: usize,
    ) {
        for i in lines.start..lines.end.min(self.lines.len()) {
            let text = line(i);
            let ins = extra(i);
            let wide = text.chars().count() + ins.iter().map(|e| e.1).sum::<usize>();
            self.lines[i] = if wide > self.cols {
                wrap_line_with(&text, self.cols, tab, &ins)
            } else {
                (0, Vec::new())
            };
        }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Where line `l`'s later rows start (char columns).
    pub fn breaks(&self, l: usize) -> &[u32] {
        self.lines.get(l).map_or(&[], |(_, b)| b.as_slice())
    }

    /// How far line `l`'s later rows are indented (columns).
    pub fn indent(&self, l: usize) -> usize {
        self.lines.get(l).map_or(0, |(i, _)| *i as usize)
    }

    /// The lines that wrap, with how many rows they add.
    pub fn wrapped(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, (_, b))| !b.is_empty())
            .map(|(l, (_, b))| (l, b.len()))
    }

    /// The row of line `l` (0 for its first) char column `col` is on.
    pub fn sub_of(&self, l: usize, col: usize) -> usize {
        self.breaks(l).partition_point(|&b| b as usize <= col)
    }

    /// Row `sub` of line `l`: its first and end char columns (`len` the
    /// line's length).
    pub fn segment(&self, l: usize, sub: usize, len: usize) -> (usize, usize) {
        let b = self.breaks(l);
        let start = if sub == 0 {
            0
        } else {
            b.get(sub - 1).map_or(len, |&c| c as usize)
        };
        let end = b.get(sub).map_or(len, |&c| c as usize);
        (start, end)
    }
}

/// One line's soft wrap for `cols` columns: its continuation indent (its
/// own indent, at most half the width) and where its later rows start,
/// at the last space that fits (the space stays at the end of the row),
/// else mid-word. Tabs go to the next stop of `tab`.
pub fn wrap_line(text: &str, cols: usize, tab: usize) -> (u32, Vec<u32>) {
    wrap_line_with(text, cols, tab, &[])
}

/// [`wrap_line`] with `extra` columns drawn before char columns (column,
/// width; D-1092). What's drawn before a row's first char stays at the
/// end of the row before.
pub fn wrap_line_with(
    text: &str,
    cols: usize,
    tab: usize,
    extra: &[(usize, usize)],
) -> (u32, Vec<u32>) {
    let ins = |k: usize| -> usize { extra.iter().filter(|e| e.0 == k).map(|e| e.1).sum() };
    let chars: Vec<char> = text.trim_end_matches(['\n', '\r']).chars().collect();
    let cols = cols.max(8);
    let width = |c: char, at: usize| {
        if c == '\t' {
            tab.max(1) - at % tab.max(1)
        } else {
            1
        }
    };
    let mut col = 0;
    let indent_w: usize = chars
        .iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .map(|&c| {
            let w = width(c, col);
            col += w;
            w
        })
        .sum();
    let indent = indent_w.min(cols / 2);
    let mut breaks = Vec::new();
    let mut start = 0; // char index of this row
    let mut x = 0; // columns used on this row
    let mut room = cols;
    let mut last_space: Option<usize> = None; // break here (after a space)
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let e = if i == start && i > 0 { 0 } else { ins(i) };
        let w = width(c, x + e);
        if x + e + w > room && i > start {
            let at = match last_space {
                Some(s) if s > start => s,
                _ => i,
            };
            breaks.push(at as u32);
            start = at;
            room = cols - indent;
            last_space = None;
            // Columns of what moved to the new row.
            x = (start..i)
                .map(|k| {
                    let w = if chars[k] == '\t' { tab.max(1) } else { 1 };
                    w + if k > start { ins(k) } else { 0 }
                })
                .sum();
            continue;
        }
        x += e + w;
        if c == ' ' && i + 1 < chars.len() && chars[i + 1] != ' ' && i + 1 > start {
            last_space = Some(i + 1);
        }
        i += 1;
    }
    (indent as u32, breaks)
}

#[cfg(test)]
mod wrap_tests {
    use super::*;

    /// Columns drawn before chars (D-1092) take room on the row.
    #[test]
    fn extra_columns_take_room() {
        assert_eq!(wrap_line_with("| a | b |", 10, 4, &[]).1, Vec::<u32>::new());
        // Two before the first pipe, three after `a`: 14 columns.
        let (_, b) = wrap_line_with("| a | b |", 10, 4, &[(0, 2), (3, 3)]);
        assert_eq!(b, [4], "`  | a    ` / `| b |`");
    }

    #[test]
    fn lines_wrap_at_spaces_with_their_indent() {
        assert_eq!(wrap_line("short", 20, 4), (0, vec![]));
        // "    let alpha = beta + gamma;" at 16 columns.
        let (indent, breaks) = wrap_line("    let alpha = beta + gamma;", 16, 4);
        assert_eq!(indent, 4);
        assert_eq!(
            breaks,
            [16, 23],
            "`    let alpha = ` / `beta + ` / `gamma;`"
        );
        // A word longer than the row breaks mid-word.
        assert_eq!(wrap_line("abcdefghijklmnopqrstuvwxyz", 10, 4).1, [10, 20]);
        let m = WrapMap::new(
            16,
            2,
            |_| true,
            |_| "    let alpha = beta + gamma;".into(),
            4,
        );
        assert_eq!(m.sub_of(0, 15), 0);
        assert_eq!(m.sub_of(0, 16), 1);
        assert_eq!(m.segment(0, 1, 29), (16, 23));
        assert_eq!(m.wrapped().collect::<Vec<_>>(), [(0, 2), (1, 2)]);
    }
}
