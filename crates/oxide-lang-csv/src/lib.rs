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
    CommentContribution, FileIcon, FormField, Language, LanguageContributions, TableContribution,
    TableFormat, TableText,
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
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            new_files: Vec::new(),
            tables: vec![TableContribution {
                extensions: vec!["csv", "tsv", "tab"],
                read,
                write,
                write_row: Some(write_row),
                format: Some(TableFormat {
                    title: "Configure CSV Format",
                    fields: format_fields,
                    options: format_options,
                    presets,
                }),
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

/// How a file writes its values (S26, IntelliJ's Configure CSV Format):
/// detected from the text unless the file's format says otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub delimiter: String,
    /// `\n` or `\r\n` (or another text between records).
    pub record: String,
    pub final_newline: bool,
    /// The quote character (`None`: values are never quoted).
    pub quote: Option<char>,
    /// Quotes inside a quoted value: doubled (`""`), else `\"`.
    pub escape_double: bool,
    pub policy: Policy,
    /// A value meaning NULL (shown as `<null>` in the table).
    pub null_text: String,
    pub row_prefix: String,
    pub row_suffix: String,
    pub trim: bool,
    /// The first row is the header: always, never, or as it looks.
    pub header: Option<bool>,
    /// Lines starting with this are comments, kept but not rows.
    pub comment: String,
}

/// When values are quoted on writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    AsNeeded,
    Always,
    Never,
}

/// How a NULL value shows in the table.
pub const NULL_CELL: &str = "<null>";

/// The old name for the detected part of a format.
pub type Dialect = Format;

impl Format {
    pub fn delimiter_char(&self) -> char {
        self.delimiter.chars().next().unwrap_or(',')
    }
}

/// The dialect of `text` (`extension` decides tabs for TSV).
pub fn dialect(text: &str, extension: &str) -> Format {
    let crlf = text.contains("\r\n");
    let final_newline = text.ends_with('\n');
    let ext = extension.to_ascii_lowercase();
    let delimiter = if ext == "tsv" || ext == "tab" {
        '\t'
    } else {
        sniff(text)
    };
    Format {
        delimiter: delimiter.to_string(),
        record: if crlf { "\r\n" } else { "\n" }.into(),
        final_newline,
        quote: Some('"'),
        escape_double: true,
        policy: Policy::AsNeeded,
        null_text: String::new(),
        row_prefix: String::new(),
        row_suffix: String::new(),
        trim: false,
        header: None,
        comment: "#".into(),
    }
}

/// `\t`, `\n`, `\r` and `\\` as typed in a field, read.
fn unescape(s: &str) -> String {
    s.replace("\\t", "\t")
        .replace("\\n", "\n")
        .replace("\\r", "\r")
        .replace("\\\\", "\\")
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// The file's format: its options (JSON, as Configure Format writes them)
/// over what the text shows.
pub fn format(text: &str, extension: &str, options: &str) -> Format {
    let mut f = dialect(text, extension);
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str::<serde_json::Value>(options)
    else {
        return f;
    };
    let s = |k: &str| o.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let b = |k: &str| o.get(k).and_then(|v| v.as_bool());
    if let Some(d) = s("delimiter").filter(|d| !d.is_empty()) {
        f.delimiter = d;
    }
    if let Some(r) = s("record").filter(|r| !r.is_empty()) {
        f.record = r;
    }
    if let Some(q) = s("quote") {
        f.quote = q.chars().next();
    }
    if let Some(e) = s("escape") {
        f.escape_double = e != "backslash";
    }
    if let Some(p) = s("policy") {
        f.policy = match p.as_str() {
            "always" => Policy::Always,
            "never" => Policy::Never,
            _ => Policy::AsNeeded,
        };
    }
    for (k, slot) in [
        ("null", &mut f.null_text),
        ("prefix", &mut f.row_prefix),
        ("suffix", &mut f.row_suffix),
        ("comment", &mut f.comment),
    ] {
        if let Some(v) = s(k) {
            *slot = v;
        }
    }
    if let Some(t) = b("trim") {
        f.trim = t;
    }
    f.header = match s("header").as_deref() {
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => f.header,
    };
    f
}

/// The delimiter that splits the first lines into the same number of
/// fields (more than one), the most fields winning; `,` otherwise.
fn sniff(text: &str) -> char {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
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
    parse(
        text,
        &Format {
            delimiter: d.to_string(),
            comment: String::new(),
            ..dialect("", "csv")
        },
    )
    .0
}

/// What reading gives: the records, each one's bytes in the text, and
/// comment lines (before which record, the line).
type Parsed = (
    Vec<Vec<String>>,
    Vec<std::ops::Range<usize>>,
    Vec<(usize, String)>,
);

/// Records by the format: values, their spans, and comments kept.
fn parse(text: &str, f: &Format) -> Parsed {
    let mut out = Vec::new();
    let mut spans = Vec::new();
    let mut kept = Vec::new();
    let b = text.as_bytes();
    let delim = f.delimiter.as_bytes();
    let rec = f.record.as_bytes();
    let quote = f.quote.map(|q| q as u8).filter(|q| q.is_ascii());
    let mut i = 0;
    let n = b.len();
    while i < n {
        let start = i;
        // A comment line, kept whole.
        if !f.comment.is_empty() && text[i..].starts_with(&f.comment) {
            let end = text[i..].find('\n').map_or(n, |e| i + e + 1);
            kept.push((
                out.len(),
                text[i..end].trim_end_matches(['\n', '\r']).to_string(),
            ));
            i = end;
            continue;
        }
        let mut row: Vec<String> = Vec::new();
        let mut field: Vec<u8> = Vec::new();
        let mut at_start = true;
        let mut quoted = false;
        let mut was_quoted = false;
        // The row's prefix.
        if !f.row_prefix.is_empty() && text[i..].starts_with(&f.row_prefix) {
            i += f.row_prefix.len();
        }
        let mut ended = false;
        while i < n {
            let c = b[i];
            if quoted {
                if Some(c) == quote {
                    if f.escape_double && b.get(i + 1) == quote.as_ref() {
                        field.push(c);
                        i += 2;
                        continue;
                    }
                    quoted = false;
                    i += 1;
                    continue;
                }
                if !f.escape_double && c == b'\\' && b.get(i + 1).is_some() {
                    field.push(b[i + 1]);
                    i += 2;
                    continue;
                }
                field.push(c);
                i += 1;
                continue;
            }
            // Trimming: space before a value (a quote after it opens).
            if f.trim && at_start && (c == b' ' || c == b'\t') && !delim.starts_with(&[c]) {
                i += 1;
                continue;
            }
            if at_start && Some(c) == quote {
                quoted = true;
                was_quoted = true;
                at_start = false;
                i += 1;
                continue;
            }
            if !delim.is_empty() && b[i..].starts_with(delim) {
                row.push(finish(&mut field, was_quoted, f));
                was_quoted = false;
                at_start = true;
                i += delim.len();
                continue;
            }
            // The end of the record: its separator (a lone `\n` too when
            // it's `\r\n`), after the row's suffix.
            let rec_here = b[i..].starts_with(rec)
                || (rec == b"\r\n" && c == b'\n')
                || (rec == b"\n" && c == b'\r' && b.get(i + 1) == Some(&b'\n'));
            if rec_here {
                let len = if b[i..].starts_with(b"\r\n") {
                    2
                } else if b[i..].starts_with(rec) {
                    rec.len()
                } else {
                    1
                };
                strip_suffix(&mut field, f);
                row.push(finish(&mut field, was_quoted, f));
                i += len;
                ended = true;
                break;
            }
            field.push(c);
            at_start = false;
            i += 1;
        }
        if !ended {
            strip_suffix(&mut field, f);
            row.push(finish(&mut field, was_quoted, f));
        }
        let end = if ended {
            // The record's own bytes, without its separator.
            let mut e = i;
            if text[..e].ends_with("\r\n") {
                e -= 2;
            } else if text[..e].ends_with('\n') || text[..e].ends_with(&f.record) {
                e -= if text[..e].ends_with('\n') {
                    1
                } else {
                    f.record.len()
                };
            }
            e
        } else {
            i
        };
        spans.push(start..end);
        out.push(row);
    }
    (out, spans, kept)
}

fn strip_suffix(field: &mut Vec<u8>, f: &Format) {
    if !f.row_suffix.is_empty() && field.ends_with(f.row_suffix.as_bytes()) {
        field.truncate(field.len() - f.row_suffix.len());
    }
}

fn finish(field: &mut Vec<u8>, quoted: bool, f: &Format) -> String {
    let mut s = String::from_utf8_lossy(field).into_owned();
    field.clear();
    if f.trim && !quoted {
        s = s.trim().to_string();
    }
    if !quoted && !f.null_text.is_empty() && s == f.null_text {
        return NULL_CELL.into();
    }
    s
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
pub fn read(text: &str, extension: &str, options: &str) -> TableText {
    let f = format(text, extension, options);
    let (mut rows, spans, kept) = parse(text, &f);
    let header = match f.header {
        Some(h) => h && !rows.is_empty(),
        None => has_header(&rows),
    };
    let header = header.then(|| rows.remove(0));
    TableText {
        header,
        rows,
        spans,
        kept,
    }
}

/// A field as written, quoted as the policy says.
fn field(s: &str, f: &Format) -> String {
    if s == NULL_CELL && !f.null_text.is_empty() {
        return f.null_text.clone();
    }
    let Some(q) = f.quote else {
        return s.to_string();
    };
    let needs = match f.policy {
        Policy::Always => true,
        Policy::Never => false,
        Policy::AsNeeded => {
            s.contains(f.delimiter.as_str())
                || s.contains(q)
                || s.contains('\n')
                || s.contains('\r')
                || s.starts_with(' ')
                || s.ends_with(' ')
                || (!f.null_text.is_empty() && s == f.null_text)
        }
    };
    if needs {
        let esc = if f.escape_double {
            format!("{q}{q}")
        } else {
            format!("\\{q}")
        };
        let inner = if f.escape_double {
            s.replace(q, &esc)
        } else {
            s.replace('\\', "\\\\").replace(q, &esc)
        };
        format!("{q}{inner}{q}")
    } else {
        s.to_string()
    }
}

/// One record as written (no record separator).
pub fn write_record(record: &[String], f: &Format) -> String {
    format!(
        "{}{}{}",
        f.row_prefix,
        record
            .iter()
            .map(|c| field(c, f))
            .collect::<Vec<_>>()
            .join(&f.delimiter),
        f.row_suffix
    )
}

/// One row as written in `original`'s format (a cell's edit, written in
/// place, S26).
pub fn write_row(record: &[String], original: &str, extension: &str, options: &str) -> String {
    write_record(record, &format(original, extension, options))
}

/// Write `table` in the style of `original`.
pub fn write(table: &TableText, original: &str, extension: &str, options: &str) -> String {
    let f = format(original, extension, options);
    let mut lines: Vec<String> = Vec::new();
    let records: Vec<&Vec<String>> = table.header.iter().chain(&table.rows).collect();
    let mut kept = table.kept.iter().peekable();
    for (k, r) in records.iter().enumerate() {
        while let Some((at, line)) = kept.peek() {
            if *at > k {
                break;
            }
            lines.push(line.clone());
            kept.next();
        }
        lines.push(write_record(r, &f));
    }
    lines.extend(kept.map(|(_, l)| l.clone()));
    let mut out = lines.join(&f.record);
    if f.final_newline || original.is_empty() {
        out.push_str(&f.record);
    }
    out
}

/// Configure Format's fields (S26): the file's format now.
pub fn format_fields(options: &str, text: &str, extension: &str) -> Vec<FormField> {
    let f = format(text, extension, options);
    let t = |label: &'static str, value: String| FormField {
        label,
        value,
        toggle: false,
    };
    vec![
        t("Value separator (\\t for a tab)", escape(&f.delimiter)),
        t("Record separator (\\n, \\r\\n)", escape(&f.record)),
        t(
            "Quote character (empty: none)",
            f.quote.map_or_else(String::new, |q| q.to_string()),
        ),
        t(
            "Quotes in values: double or backslash",
            if f.escape_double {
                "double"
            } else {
                "backslash"
            }
            .into(),
        ),
        t(
            "Quote values: as needed, always or never",
            match f.policy {
                Policy::AsNeeded => "as needed",
                Policy::Always => "always",
                Policy::Never => "never",
            }
            .into(),
        ),
        t("NULL text", f.null_text.clone()),
        t("Row prefix", f.row_prefix.clone()),
        t("Row suffix", f.row_suffix.clone()),
        t("Comment lines start with", f.comment.clone()),
        t(
            "First row is the header: auto, yes or no",
            match f.header {
                None => "auto",
                Some(true) => "yes",
                Some(false) => "no",
            }
            .into(),
        ),
        FormField {
            label: "Trim whitespace",
            value: f.trim.to_string(),
            toggle: true,
        },
    ]
}

/// Configure Format's answer as the file's options.
pub fn format_options(values: &[String]) -> String {
    let v = |i: usize| {
        values
            .get(i)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let policy = match v(4).to_ascii_lowercase().as_str() {
        "always" => "always",
        "never" => "never",
        _ => "needed",
    };
    let header = match v(9).to_ascii_lowercase().as_str() {
        "yes" | "true" => "yes",
        "no" | "false" => "no",
        _ => "auto",
    };
    serde_json::json!({
        "delimiter": unescape(&values.first().cloned().unwrap_or_default()),
        "record": unescape(&v(1)),
        "quote": v(2),
        "escape": if v(3).eq_ignore_ascii_case("backslash") { "backslash" } else { "double" },
        "policy": policy,
        "null": values.get(5).cloned().unwrap_or_default(),
        "prefix": values.get(6).cloned().unwrap_or_default(),
        "suffix": values.get(7).cloned().unwrap_or_default(),
        "comment": v(8),
        "header": header,
        "trim": v(10) == "true",
    })
    .to_string()
}

/// The presets (S26): their names and options.
pub fn presets() -> Vec<(&'static str, String)> {
    let opt = |d: &str| serde_json::json!({ "delimiter": d }).to_string();
    vec![
        ("CSV", opt(",")),
        ("TSV", opt("\t")),
        ("Pipe-separated", opt("|")),
        ("Semicolon-separated", opt(";")),
    ]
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
        assert_eq!(dialect("a;b;c\n1;2;3\n", "csv").delimiter_char(), ';');
        assert_eq!(dialect("a,b\n1,2\n", "csv").delimiter_char(), ',');
        assert_eq!(dialect("a\tb\n1\t2\n", "csv").delimiter_char(), '\t');
        assert_eq!(dialect("a,b\n", "tsv").delimiter_char(), '\t');
        assert_eq!(dialect("a|b|c\n1|2|3", "csv").delimiter_char(), '|');
        // A comma inside quotes doesn't count.
        assert_eq!(
            dialect("\"x,y\";z\n\"1,2\";3\n", "csv").delimiter_char(),
            ';'
        );
        let d = dialect("a,b\r\n1,2", "csv");
        assert!(d.record == "\r\n" && !d.final_newline);
    }

    #[test]
    fn headers_are_recognised() {
        assert!(read("name,age\nAda,36\n", "csv", "").header.is_some());
        assert!(read("1,2\n3,4\n", "csv", "").header.is_none(), "numbers");
        assert!(read("x,x\ny,z\n", "csv", "").header.is_none(), "repeated");
        assert!(read("only,a,row\n", "csv", "").header.is_none(), "one row");
    }

    /// Formats (S26): another separator, row prefixes and suffixes, a
    /// NULL text, backslash escapes, a quoting policy, trimming, a forced
    /// header; comment lines kept where they were; each record's span.
    #[test]
    fn formats() {
        let opts = serde_json::json!({
            "delimiter": "|", "prefix": "[", "suffix": "]", "null": "\\N",
            "escape": "backslash", "trim": true, "header": "no",
        })
        .to_string();
        let text = "# exported\n[a | \"b \\\"q\\\"\"|\\N]\n# middle\n[c|d]\n";
        let t = read(text, "csv", &opts);
        assert!(t.header.is_none());
        assert_eq!(t.rows, [vec!["a", "b \"q\"", NULL_CELL], vec!["c", "d"]]);
        assert_eq!(
            t.kept,
            [(0, "# exported".to_string()), (1, "# middle".to_string())]
        );
        assert_eq!(&text[t.spans[0].clone()], "[a | \"b \\\"q\\\"\"|\\N]");
        assert_eq!(&text[t.spans[1].clone()], "[c|d]");
        // Written back with its comments, NULL and escapes.
        let back = write(&t, text, "csv", &opts);
        assert_eq!(
            back,
            "# exported\n[a|\"b \\\"q\\\"\"|\\N]\n# middle\n[c|d]\n"
        );
        // One row in place.
        assert_eq!(
            write_row(&["x".into(), "y z".into()], text, "csv", &opts),
            "[x|y z]"
        );
        let always = serde_json::json!({ "policy": "always" }).to_string();
        assert_eq!(write_row(&["1".into()], "a,b\n", "csv", &always), "\"1\"");
        // The form and back.
        let fields = format_fields(&opts, text, "csv");
        let values: Vec<String> = fields.iter().map(|f| f.value.clone()).collect();
        assert_eq!(
            format(text, "csv", &format_options(&values)),
            format(text, "csv", &opts)
        );
        assert_eq!(presets().len(), 4);
    }

    /// Records' spans with CRLF, quotes over lines and no final newline.
    #[test]
    fn spans() {
        let text = "a,b\r\n\"x\r\ny\",2\r\nlast,3";
        let t = read(text, "csv", "");
        let spans: Vec<&str> = t.spans.iter().map(|s| &text[s.clone()]).collect();
        assert_eq!(spans, ["a,b", "\"x\r\ny\",2", "last,3"]);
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
            let t = read(text, ext, "");
            assert_eq!(write(&t, text, ext, ""), text, "{text:?}");
        }
        let text = "name,age\nAda,36\nGrace,85\n";
        let mut t = read(text, "csv", "");
        t.rows[1][1] = "86".into();
        assert_eq!(write(&t, text, "csv", ""), "name,age\nAda,36\nGrace,86\n");
        t.rows[0][0] = "Ada, Countess".into();
        assert!(write(&t, text, "csv", "").contains("\"Ada, Countess\""));
    }
}

#[cfg(test)]
mod measure {
    /// How long a large file takes (`cargo test --release -- --ignored
    /// measure --nocapture`).
    #[test]
    #[ignore]
    fn large_file_costs() {
        let mut text = String::from("id,name,city,amount,note\n");
        let mut i = 0u64;
        while text.len() < 100 << 20 {
            text.push_str(&format!(
                "{i},Name {i},\"City, {}\",{}.{:02},plain note here\n",
                i % 97,
                i * 7 % 10000,
                i % 100
            ));
            i += 1;
        }
        let t = std::time::Instant::now();
        let table = super::read(&text, "csv", "");
        let read = t.elapsed();
        let t = std::time::Instant::now();
        let back = super::write(&table, &text, "csv", "");
        let write = t.elapsed();
        assert_eq!(back.len(), text.len());
        eprintln!(
            "{} MB, {} rows: read {read:?}, write {write:?}",
            text.len() >> 20,
            table.rows.len()
        );
    }
}
