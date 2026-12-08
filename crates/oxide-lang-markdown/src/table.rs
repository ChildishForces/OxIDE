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

/// A row's cells' rooms (chars between its pipes or edges), as
/// [`segments`] has them, without their text: for finding every table on
/// each edit (D-1092).
fn rooms(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut pipes = Vec::new();
    let (mut code, mut escaped) = (false, false);
    let (mut lead, mut in_lead, mut end) = (0, true, 0);
    for (i, c) in line.chars().enumerate() {
        if in_lead && c.is_whitespace() {
            lead = i + 1;
        } else {
            in_lead = false;
        }
        if !c.is_whitespace() {
            end = i + 1;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '`' => code = !code,
            '|' if !code => pipes.push(i),
            _ => {}
        }
    }
    let mut a = lead;
    let mut ps = pipes.as_slice();
    if ps.first() == Some(&lead) {
        a = lead + 1;
        ps = &ps[1..];
    }
    let mut out = Vec::with_capacity(ps.len() + 1);
    for &p in ps {
        out.push(a..p);
        a = p + 1;
    }
    if a < end {
        out.push(a..end);
    }
    out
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

/// Align table cells visually (D-1092): IntelliJ's setting on Languages
/// & Frameworks ▸ Markdown.
pub const ALIGN_VISUALLY: &str = "markdown.tables.alignVisually";
/// Table inlays (D-1092): IntelliJ's Editor ▸ Inlay Hints ▸ Markdown.
pub const INLAYS: &str = "markdown.tables.inlays";

pub fn settings(page: &'static str) -> Vec<oxide_workbench::settings::SettingDef> {
    use oxide_workbench::settings::SettingDef;
    vec![
        SettingDef::bool(ALIGN_VISUALLY, "Align table cells visually", page, true).help(
            "A table's cells and pipes are lined up in the editor as its columns' widest cells need, without changing the text.",
        ),
        SettingDef::bool(INLAYS, "Table inlays", "Editor/Inlay Hints", true)
            .help("Markers over a Markdown table's columns and before its rows. Click one for what to do with its column or row: move, insert, select, align or remove.")
            .section("Markdown"),
    ]
}

/// Tables in Markdown files (D-1092): lined up in the view, with markers
/// whose toolbars offer the table actions (D-677), as IntelliJ's
/// (`Markdown.TableColumnActions` and `Markdown.TableRowActions`, their
/// icons too; D-1095).
pub fn contribution(
    extensions: Vec<&'static str>,
) -> oxide_workbench::language::TablesContribution {
    use oxide_workbench::language::TableAction;
    macro_rules! own {
        ($file:literal) => {{
            fn f() -> oxide_render::Icon {
                use std::sync::OnceLock;
                static ICON: OnceLock<oxide_render::Icon> = OnceLock::new();
                ICON.get_or_init(|| {
                    oxide_render::Icon::from_svg(include_bytes!(concat!("../icons/", $file)))
                        .expect("bundled icon is valid SVG")
                })
                .clone()
            }
            f as fn() -> oxide_render::Icon
        }};
    }
    macro_rules! platform {
        ($name:ident) => {{
            fn f() -> oxide_render::Icon {
                oxide_ui::icons::$name().clone()
            }
            f as fn() -> oxide_render::Icon
        }};
    }
    let a = |action, title, icon| TableAction {
        action,
        title,
        icon,
    };
    oxide_workbench::language::TablesContribution {
        extensions,
        make: make_finder,
        column_actions: vec![
            vec![
                a(
                    "markdown.table.moveColumnLeft",
                    "Move Column Left",
                    platform!(general_left),
                ),
                a(
                    "markdown.table.moveColumnRight",
                    "Move Column Right",
                    platform!(general_right),
                ),
            ],
            vec![
                a(
                    "markdown.table.insertColumnLeft",
                    "Insert Column Left",
                    own!("addColumnLeft.svg"),
                ),
                a(
                    "markdown.table.insertColumnRight",
                    "Insert Column Right",
                    own!("addColumnRight.svg"),
                ),
            ],
            vec![a(
                "markdown.table.selectColumn",
                "Select Column Cells",
                own!("inSelection.svg"),
            )],
            vec![
                a(
                    "markdown.table.alignLeft",
                    "Align Left",
                    own!("leftAlign.svg"),
                ),
                a(
                    "markdown.table.alignCenter",
                    "Align Center",
                    own!("centerAlign.svg"),
                ),
                a(
                    "markdown.table.alignRight",
                    "Align Right",
                    own!("rightAlign.svg"),
                ),
            ],
            vec![a(
                "markdown.table.removeColumn",
                "Remove Column",
                platform!(general_delete),
            )],
        ],
        row_actions: vec![
            vec![
                a(
                    "markdown.table.moveRowUp",
                    "Move Row Up",
                    platform!(arrow_up),
                ),
                a(
                    "markdown.table.moveRowDown",
                    "Move Row Down",
                    platform!(arrow_down),
                ),
            ],
            vec![
                a(
                    "markdown.table.insertRowAbove",
                    "Insert Row Above",
                    own!("addRowAbove.svg"),
                ),
                a(
                    "markdown.table.insertRowBelow",
                    "Insert Row Below",
                    own!("addRowBelow.svg"),
                ),
            ],
            vec![a(
                "markdown.table.selectRow",
                "Select Row",
                own!("inSelection.svg"),
            )],
            vec![a(
                "markdown.table.removeRow",
                "Remove Row",
                platform!(general_delete),
            )],
        ],
        column_select: "markdown.table.selectColumn",
        row_select: "markdown.table.selectRow",
    }
}

fn make_finder(
    s: &oxide_workbench::settings::Settings,
) -> Option<(oxide_editor::TableFinder, oxide_editor::TableOptions)> {
    let options = oxide_editor::TableOptions {
        align: s.bool(ALIGN_VISUALLY),
        markers: s.bool(INLAYS),
    };
    (options.align || options.markers).then(|| {
        (
            std::sync::Arc::new(find) as oxide_editor::TableFinder,
            options,
        )
    })
}

/// Every table in `rope` (D-1092): a header row, its delimiter row (as
/// many cells), and the rows after it with a pipe, outside fenced code.
pub fn find(rope: &Rope) -> Vec<oxide_editor::TextTable> {
    use oxide_editor::{CellAlign, TableCell, TableRow, TextTable};
    let text = rope.to_string();
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut out = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_start();
        // Fenced code: from ``` or ~~~ to as many again.
        let mark = t.chars().next().filter(|c| *c == '`' || *c == '~');
        if let Some(c) = mark {
            let n = t.chars().take_while(|x| *x == c).count();
            if n >= 3 {
                match fence {
                    None => fence = Some((c, n)),
                    Some((f, m)) if f == c && n >= m && t[n..].trim().is_empty() => fence = None,
                    _ => {}
                }
                i += 1;
                continue;
            }
        }
        if fence.is_some()
            || !line.contains('|')
            || i + 1 >= lines.len()
            || !lines[i + 1].contains('-')
            || !is_delimiter(lines[i + 1])
        {
            i += 1;
            continue;
        }
        let rule = segments(lines[i + 1]);
        if rooms(line).len() != rule.len() {
            i += 1;
            continue;
        }
        let aligns: Vec<CellAlign> = rule
            .iter()
            .map(|(t, ..)| match align_of(t) {
                Align::Right => CellAlign::Right,
                Align::Center => CellAlign::Center,
                _ => CellAlign::Left,
            })
            .collect();
        let row = |l: &str, rule: bool| TableRow {
            cells: rooms(l)
                .into_iter()
                .enumerate()
                .map(|(k, room)| TableCell {
                    room,
                    align: aligns.get(k).copied().unwrap_or_default(),
                })
                .collect(),
            rule,
        };
        let mut rows = vec![row(line, false), row(lines[i + 1], true)];
        let mut j = i + 2;
        while j < lines.len() && lines[j].contains('|') && !lines[j].trim().is_empty() {
            let t = lines[j].trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                break;
            }
            rows.push(row(lines[j], false));
            j += 1;
        }
        out.push(TextTable {
            first_line: i,
            rows,
        });
        i = j;
    }
    out
}

/// IntelliJ's "Incorrect table formatting" (D-1092).
pub const INCORRECT_FORMATTING: &str = "MarkdownIncorrectTableFormatting";

/// Tables whose text isn't lined up (D-1092), as IntelliJ's inspection:
/// a weak warning over each, its fix the table lined up.
pub fn inspections(
    extensions: Vec<&'static str>,
) -> oxide_workbench::inspections::InspectionContribution {
    use oxide_workbench::inspections::{
        InspectionContribution, InspectionDef, Level, LocalRequest,
    };
    InspectionContribution {
        extensions,
        catalogue: Some(|| {
            vec![InspectionDef {
                description: "A table whose columns aren't lined up in its text: each cell padded to its column's widest, as its delimiter row aligns it. The fix lines it up.".into(),
                level: Level::WeakWarning,
                cleanup: true,
                batch: true,
                ..InspectionDef::new(INCORRECT_FORMATTING, "Incorrect table formatting", &["Markdown"])
            }]
        }),
        local: Some((
            "Markdown",
            std::sync::Arc::new(|req: &LocalRequest| {
                if !(req.enabled)(INCORRECT_FORMATTING) {
                    return Vec::new();
                }
                unformatted(req.text)
            }),
        )),
        ..Default::default()
    }
}

/// Each table in `text` that isn't lined up, with its fix.
fn unformatted(text: &str) -> Vec<oxide_workbench::inspections::Found> {
    use oxide_workbench::inspections::{Fix, FixAction, Found};
    let rope = Rope::from_str(text);
    let mut out = Vec::new();
    for t in find(&rope) {
        let last = t.first_line + t.rows.len() - 1;
        let start = rope.line_to_byte(t.first_line);
        let line = rope.line(last).to_string();
        let end = rope.line_to_byte(last) + line.trim_end_matches(['\n', '\r']).len();
        let own = &text[start..end];
        // Lines as Table reads them (a CRLF file's returns aside).
        let lines: String = own
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect::<Vec<_>>()
            .join("\n");
        let Some(table) = Table::parse(&lines, t.first_line) else {
            continue;
        };
        let fmt = table.formatted().text;
        if fmt == lines {
            continue;
        }
        let fixed = if own.contains("\r\n") {
            fmt.replace('\n', "\r\n")
        } else {
            fmt
        };
        out.push(Found {
            range: start..end,
            id: INCORRECT_FORMATTING.into(),
            message: "Table is not correctly formatted".into(),
            fixes: vec![Fix {
                title: "Reformat table".into(),
                action: FixAction::Edits(vec![(start..end, fixed)]),
            }],
        });
    }
    out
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

    #[test]
    fn finds_tables_for_the_editor() {
        let rope = Rope::from_str(
            "# T\n\n| a | b |\n|:-|--:|\n| 1 | 22 |\n\n```\n| x | y |\n|---|---|\n```\n\na | b\n--|--\n",
        );
        let t = find(&rope);
        assert_eq!(t.len(), 2, "not the one in code: {t:?}");
        assert_eq!(t[0].first_line, 2);
        assert_eq!(t[0].rows.len(), 3);
        assert!(t[0].rows[1].rule && !t[0].rows[2].rule);
        assert_eq!(t[0].rows[2].cells[1].room, 5..9);
        assert_eq!(t[0].rows[0].cells[1].align, oxide_editor::CellAlign::Right);
        assert_eq!(t[1].first_line, 11);
        assert_eq!(t[1].rows[0].cells[0].room, 0..2);
    }

    #[test]
    fn rooms_are_the_segments_rooms() {
        for l in [
            "| a | b |",
            "a | b",
            "  | `x|y` | z\\| |",
            "|---|:-:|",
            "| |",
        ] {
            let seg: Vec<_> = segments(l).into_iter().map(|(.., a, b)| a..b).collect();
            assert_eq!(rooms(l), seg, "{l}");
        }
    }

    #[test]
    fn unformatted_tables_are_found_with_their_fix() {
        let text = "x\n\n| a | b |\n|---|---|\n| long | 1 |\n\n| ok  | b   |\n|-----|-----|\n| yes | 1   |\n";
        let found = unformatted(text);
        assert_eq!(found.len(), 1, "the lined-up one isn't");
        let f = &found[0];
        assert_eq!(&text[f.range.clone()], "| a | b |\n|---|---|\n| long | 1 |");
        let oxide_workbench::inspections::FixAction::Edits(e) = &f.fixes[0].action else {
            panic!("edits");
        };
        assert_eq!(e[0].1, "| a    | b   |\n|------|-----|\n| long | 1   |");
    }
}
