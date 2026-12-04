//! A table's Export (S19), as IntelliJ's data extractors: the whole
//! table (its header and every row) written as CSV, TSV, Markdown, HTML,
//! JSON or SQL `INSERT` statements, to the clipboard (Export Table to
//! Clipboard) or a file (Export Table to File…).

use crate::language::TableText;

/// A format a table is exported in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extractor {
    Csv,
    Tsv,
    Markdown,
    Html,
    Json,
    SqlInserts,
}

impl Extractor {
    pub const ALL: [Extractor; 6] = [
        Extractor::Csv,
        Extractor::Tsv,
        Extractor::Markdown,
        Extractor::Html,
        Extractor::Json,
        Extractor::SqlInserts,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Extractor::Csv => "CSV",
            Extractor::Tsv => "TSV",
            Extractor::Markdown => "Markdown",
            Extractor::Html => "HTML Table",
            Extractor::Json => "JSON",
            Extractor::SqlInserts => "SQL Inserts",
        }
    }

    /// The extension of a file it's saved to.
    pub fn extension(self) -> &'static str {
        match self {
            Extractor::Csv => "csv",
            Extractor::Tsv => "tsv",
            Extractor::Markdown => "md",
            Extractor::Html => "html",
            Extractor::Json => "json",
            Extractor::SqlInserts => "sql",
        }
    }
}

/// The table's columns' titles: its header, else "Column 1", ….
fn titles(t: &TableText) -> Vec<String> {
    let width = t
        .rows
        .iter()
        .map(Vec::len)
        .chain(t.header.as_ref().map(Vec::len))
        .max()
        .unwrap_or(0);
    (0..width)
        .map(|i| {
            t.header
                .as_ref()
                .and_then(|h| h.get(i))
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Column {}", i + 1))
        })
        .collect()
}

fn cell(row: &[String], i: usize) -> &str {
    row.get(i).map_or("", String::as_str)
}

/// A field separated by `sep`, quoted only when it has to be (RFC 4180).
fn dsv_field(s: &str, sep: char) -> String {
    if s.contains([sep, '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A SQL value: a number as it is, empty as `NULL`, else a quoted string.
fn sql_value(s: &str) -> String {
    if s.is_empty() {
        "NULL".into()
    } else if s.parse::<f64>().is_ok() && !s.starts_with('+') && s.trim() == s {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "''"))
    }
}

/// A SQL identifier, quoted when it isn't a plain word.
fn sql_name(s: &str) -> String {
    let plain = !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
}

/// `t` written in `format`; `table` names it (SQL's table, from the file).
pub fn export(t: &TableText, format: Extractor, table: &str) -> String {
    let cols = titles(t);
    let n = cols.len();
    let mut out = String::new();
    match format {
        Extractor::Csv | Extractor::Tsv => {
            let sep = if format == Extractor::Csv { ',' } else { '\t' };
            let line = |cells: Vec<&str>| {
                cells
                    .into_iter()
                    .map(|c| dsv_field(c, sep))
                    .collect::<Vec<_>>()
                    .join(&sep.to_string())
            };
            out.push_str(&line(cols.iter().map(String::as_str).collect()));
            out.push('\n');
            for r in &t.rows {
                out.push_str(&line((0..n).map(|i| cell(r, i)).collect()));
                out.push('\n');
            }
        }
        Extractor::Markdown => {
            let esc = |s: &str| s.replace('|', "\\|").replace('\n', "<br>");
            let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
            out.push_str(&line(cols.iter().map(|c| esc(c)).collect()));
            out.push_str(&line((0..n).map(|_| "---".to_string()).collect()));
            for r in &t.rows {
                out.push_str(&line((0..n).map(|i| esc(cell(r, i))).collect()));
            }
        }
        Extractor::Html => {
            out.push_str("<table>\n  <tr>\n");
            for c in &cols {
                out.push_str(&format!("    <th>{}</th>\n", html_escape(c)));
            }
            out.push_str("  </tr>\n");
            for r in &t.rows {
                out.push_str("  <tr>\n");
                for i in 0..n {
                    out.push_str(&format!("    <td>{}</td>\n", html_escape(cell(r, i))));
                }
                out.push_str("  </tr>\n");
            }
            out.push_str("</table>\n");
        }
        Extractor::Json => {
            let rows: Vec<serde_json::Value> = t
                .rows
                .iter()
                .map(|r| {
                    let mut o = serde_json::Map::new();
                    for (i, c) in cols.iter().enumerate() {
                        o.insert(c.clone(), cell(r, i).into());
                    }
                    serde_json::Value::Object(o)
                })
                .collect();
            out = serde_json::to_string_pretty(&rows).unwrap_or_default();
            out.push('\n');
        }
        Extractor::SqlInserts => {
            let names = cols
                .iter()
                .map(|c| sql_name(c))
                .collect::<Vec<_>>()
                .join(", ");
            for r in &t.rows {
                let values = (0..n)
                    .map(|i| sql_value(cell(r, i)))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "INSERT INTO {} ({names}) VALUES ({values});\n",
                    sql_name(table)
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TableText {
        TableText {
            header: Some(vec!["name".into(), "age".into()]),
            rows: vec![vec!["Ann, Jr".into(), "36".into()], vec!["O'Neil".into()]],
            ..Default::default()
        }
    }

    #[test]
    fn every_extractor() {
        let t = table();
        assert_eq!(
            export(&t, Extractor::Csv, "people"),
            "name,age\n\"Ann, Jr\",36\nO'Neil,\n"
        );
        assert_eq!(
            export(&t, Extractor::Tsv, "people"),
            "name\tage\nAnn, Jr\t36\nO'Neil\t\n"
        );
        assert_eq!(
            export(&t, Extractor::Markdown, "people"),
            "| name | age |\n| --- | --- |\n| Ann, Jr | 36 |\n| O'Neil |  |\n"
        );
        let html = export(&t, Extractor::Html, "people");
        assert!(html.starts_with("<table>\n  <tr>\n    <th>name</th>"));
        assert!(html.contains("<td>O'Neil</td>\n    <td></td>"));
        let json: serde_json::Value =
            serde_json::from_str(&export(&t, Extractor::Json, "people")).unwrap();
        assert_eq!(json[0]["name"], "Ann, Jr");
        assert_eq!(json[1]["age"], "");
        assert_eq!(
            export(&t, Extractor::SqlInserts, "my people"),
            "INSERT INTO \"my people\" (name, age) VALUES ('Ann, Jr', 36);\n\
             INSERT INTO \"my people\" (name, age) VALUES ('O''Neil', NULL);\n"
        );
        // No header: columns are numbered.
        let t = TableText {
            header: None,
            rows: vec![vec!["a".into(), "b".into()]],
            ..Default::default()
        };
        assert_eq!(export(&t, Extractor::Csv, "x"), "Column 1,Column 2\na,b\n");
    }
}
