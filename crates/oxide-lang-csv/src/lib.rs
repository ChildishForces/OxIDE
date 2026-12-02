//! CSV and TSV (D-387): delimiter-separated values, read as a table and
//! written back in the file's own style.
//!
//! - **Reading** follows RFC 4180: fields separated by the delimiter,
//!   records by line breaks; a field in double quotes may hold the
//!   delimiter, quotes (doubled) and line breaks.
//! - **The dialect is detected:** `.tsv` and `.tab` are tab-separated; a
//!   `.csv` file's delimiter is whichever of `,` `;` tab `|` splits its
//!   first lines most consistently (`,` if none does). Its line ending
//!   (`\n` or `\r\n`) and whether it ends with one are kept.
//! - **A header** is assumed when the first row's cells are all text (no
//!   numbers), none empty and none repeated, and the file has more rows;
//!   or when a column that's numeric below starts with text.
//! - **Writing** quotes a field only when it has to (the delimiter, a
//!   quote, a line break, or space at either end), as most tools write.

use oxide_workbench::language::{
    CommentContribution, FileIcon, Language, LanguageContributions, TableContribution, TableText,
};

pub struct Csv;

impl Language for Csv {
    fn id(&self) -> &'static str {
        "csv"
    }

    fn name(&self) -> &'static str {
        "CSV"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            new_files: Vec::new(),
            tables: vec![TableContribution {
                extensions: vec!["csv", "tsv", "tab"],
                read,
                write,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: vec!["csv", "tsv", "tab"],
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/csv.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            // `#` lines are a common convention (and what ⌘/ writes).
            comments: vec![CommentContribution {
                extensions: vec!["csv", "tsv", "tab"],
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

/// How a file writes its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dialect {
    pub delimiter: char,
    pub crlf: bool,
    pub final_newline: bool,
}

/// The dialect of `text` (`extension` decides tabs for TSV).
pub fn dialect(text: &str, extension: &str) -> Dialect {
    let crlf = text.contains("\r\n");
    let final_newline = text.ends_with('\n');
    let ext = extension.to_ascii_lowercase();
    let delimiter = if ext == "tsv" || ext == "tab" {
        '\t'
    } else {
        sniff(text)
    };
    Dialect {
        delimiter,
        crlf,
        final_newline,
    }
}

/// The delimiter that splits the first lines into the same number of
/// fields (more than one), the most fields winning; `,` otherwise.
fn sniff(text: &str) -> char {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .collect();
    let mut best = (',', 0usize, false);
    for d in [',', ';', '\t', '|'] {
        let counts: Vec<usize> = lines.iter().map(|l| fields_in(l, d)).collect();
        let Some(&first) = counts.first() else {
            continue;
        };
        let steady = counts.iter().all(|&c| c == first);
        if first > 1 && (steady, first) > (best.2, best.1) {
            best = (d, first, steady);
        }
    }
    best.0
}

/// How many fields a line has, quotes respected.
fn fields_in(line: &str, d: char) -> usize {
    let mut n = 1;
    let mut quoted = false;
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c == d && !quoted {
            n += 1;
        }
    }
    n
}

/// Parse `text`'s records (RFC 4180).
pub fn records(text: &str, d: char) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut at_start = true;
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            c if c == d => {
                row.push(std::mem::take(&mut field));
                at_start = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                out.push(std::mem::take(&mut row));
                at_start = true;
                any = false;
            }
            c => {
                field.push(c);
                at_start = false;
            }
        }
    }
    if any {
        row.push(field);
        out.push(row);
    }
    out
}

fn is_number(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.parse::<f64>().is_ok()
}

/// Whether the first record is a header.
fn has_header(rows: &[Vec<String>]) -> bool {
    let Some(first) = rows.first() else {
        return false;
    };
    if rows.len() < 2 || first.iter().any(|c| is_number(c)) {
        return false;
    }
    // A column numeric below that starts with text.
    let numeric_below = (0..first.len()).any(|c| {
        rows[1..]
            .iter()
            .take(20)
            .filter_map(|r| r.get(c))
            .all(|v| is_number(v))
    });
    let distinct = {
        let mut seen = std::collections::HashSet::new();
        first
            .iter()
            .all(|c| !c.trim().is_empty() && seen.insert(c.trim()))
    };
    numeric_below || distinct
}

/// Read `text` as a table.
pub fn read(text: &str, extension: &str) -> TableText {
    let d = dialect(text, extension);
    let mut rows = records(text, d.delimiter);
    let header = has_header(&rows).then(|| rows.remove(0));
    TableText { header, rows }
}

/// A field as written: quoted only when it must be.
fn field(s: &str, d: char) -> String {
    let needs = s.contains(d)
        || s.contains('"')
        || s.contains('\n')
        || s.contains('\r')
        || s.starts_with(' ')
        || s.ends_with(' ');
    if needs {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Write `table` in the style of `original`.
pub fn write(table: &TableText, original: &str, extension: &str) -> String {
    let d = dialect(original, extension);
    let eol = if d.crlf { "\r\n" } else { "\n" };
    let lines: Vec<String> = table
        .header
        .iter()
        .chain(&table.rows)
        .map(|r| {
            r.iter()
                .map(|c| field(c, d.delimiter))
                .collect::<Vec<_>>()
                .join(&d.delimiter.to_string())
        })
        .collect();
    let mut out = lines.join(eol);
    if d.final_newline || original.is_empty() {
        out.push_str(eol);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_4180_fields() {
        let text = "a,\"b, with comma\",\"say \"\"hi\"\"\"\n1,\"two\nlines\",3\n";
        let r = records(text, ',');
        assert_eq!(r[0], ["a", "b, with comma", "say \"hi\""]);
        assert_eq!(r[1], ["1", "two\nlines", "3"]);
        assert_eq!(records("x\r\ny\r\n", ','), [["x"], ["y"]]);
        assert_eq!(records("a,,b", ','), [["a", "", "b"]]);
    }

    #[test]
    fn dialects_are_detected() {
        assert_eq!(dialect("a;b;c\n1;2;3\n", "csv").delimiter, ';');
        assert_eq!(dialect("a,b\n1,2\n", "csv").delimiter, ',');
        assert_eq!(dialect("a\tb\n1\t2\n", "csv").delimiter, '\t');
        assert_eq!(dialect("a,b\n", "tsv").delimiter, '\t');
        assert_eq!(dialect("a|b|c\n1|2|3", "csv").delimiter, '|');
        // A comma inside quotes doesn't count.
        assert_eq!(dialect("\"x,y\";z\n\"1,2\";3\n", "csv").delimiter, ';');
        let d = dialect("a,b\r\n1,2", "csv");
        assert!(d.crlf && !d.final_newline);
    }

    #[test]
    fn headers_are_recognised() {
        assert!(read("name,age\nAda,36\n", "csv").header.is_some());
        assert!(read("1,2\n3,4\n", "csv").header.is_none(), "numbers");
        assert!(read("x,x\ny,z\n", "csv").header.is_none(), "repeated");
        assert!(read("only,a,row\n", "csv").header.is_none(), "one row");
    }

    /// Written back as it was read: separator, quoting, line endings and
    /// the final newline kept; an edit changes just its field.
    #[test]
    fn round_trips_in_the_files_style() {
        for (text, ext) in [
            (
                "name;city\nAda;\"London; UK\"\nGrace;\"New \"\"York\"\"\"\n",
                "csv",
            ),
            ("a,b\r\n1,2\r\n", "csv"),
            ("a\tb\n1\t\"x\ny\"", "tsv"),
        ] {
            let t = read(text, ext);
            assert_eq!(write(&t, text, ext), text, "{text:?}");
        }
        let text = "name,age\nAda,36\nGrace,85\n";
        let mut t = read(text, "csv");
        t.rows[1][1] = "86".into();
        assert_eq!(write(&t, text, "csv"), "name,age\nAda,36\nGrace,86\n");
        t.rows[0][0] = "Ada, Countess".into();
        assert!(write(&t, text, "csv").contains("\"Ada, Countess\""));
    }
}
