//! Reformat Code, hard wrap and Fill Paragraph for Markdown (D-679,
//! D-680), after IntelliJ's Code Style ▸ Markdown: wrapping at the right
//! margin, blank lines around headings and blocks and between
//! paragraphs, one space after a heading's `#`s, a list's marker, a
//! quote's `>` and between words, tables lined up, quotes' lazy lines
//! given their `>`. Code blocks, HTML and front matter are left as they
//! are.

use std::ops::Range;

use serde_json::Value;

use crate::table::{Align, Table};

/// How tables are laid out (IntelliJ's Table style).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableStyle {
    /// Padded to each column's width.
    Aligned,
    /// One space either side of each cell.
    Compact,
    /// No spaces.
    Tight,
}

/// The Markdown code style.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub margin: usize,
    pub wrap: bool,
    pub wrap_on_typing: bool,
    pub wrap_quotes: bool,
    pub keep_line_breaks: bool,
    pub quote_arrows: bool,
    pub format_tables: bool,
    pub table_style: TableStyle,
    pub around_header: usize,
    pub around_blocks: usize,
    pub between_paragraphs: usize,
    pub space_after_header: bool,
    pub space_after_marker: bool,
    pub space_after_quote: bool,
    pub space_between_words: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            margin: 120,
            wrap: false,
            wrap_on_typing: false,
            wrap_quotes: true,
            keep_line_breaks: true,
            quote_arrows: true,
            format_tables: true,
            table_style: TableStyle::Aligned,
            around_header: 1,
            around_blocks: 1,
            between_paragraphs: 1,
            space_after_header: true,
            space_after_marker: true,
            space_after_quote: true,
            space_between_words: true,
        }
    }
}

impl Style {
    /// The style from the server's settings (`format`, as `configure`
    /// writes them).
    pub fn from_settings(settings: &Value) -> Self {
        let f = &settings["format"];
        let d = Style::default();
        let b = |k: &str, d: bool| f[k].as_bool().unwrap_or(d);
        let n = |k: &str, d: usize| f[k].as_u64().map_or(d, |v| v as usize);
        Style {
            margin: n("margin", d.margin).max(10),
            wrap: b("wrap", d.wrap),
            wrap_on_typing: b("wrapOnTyping", d.wrap_on_typing),
            wrap_quotes: b("wrapQuotes", d.wrap_quotes),
            keep_line_breaks: b("keepLineBreaks", d.keep_line_breaks),
            quote_arrows: b("quoteArrows", d.quote_arrows),
            format_tables: b("tables", d.format_tables),
            table_style: match f["tableStyle"].as_str() {
                Some("compact") => TableStyle::Compact,
                Some("tight") => TableStyle::Tight,
                _ => TableStyle::Aligned,
            },
            around_header: n("aroundHeader", d.around_header),
            around_blocks: n("aroundBlocks", d.around_blocks),
            between_paragraphs: n("betweenParagraphs", d.between_paragraphs),
            space_after_header: b("spaceAfterHeader", d.space_after_header),
            space_after_marker: b("spaceAfterMarker", d.space_after_marker),
            space_after_quote: b("spaceAfterQuote", d.space_after_quote),
            space_between_words: b("spaceBetweenWords", d.space_between_words),
        }
    }
}

/// What a line is, for formatting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Blank,
    /// Left as it is: code, HTML, front matter.
    Verbatim,
    Heading,
    Table,
    Rule,
    /// Text: a paragraph's, a list item's, a quote's.
    Text,
}

/// The lines of `text` and what each is.
fn classify(lines: &[&str]) -> Vec<Kind> {
    let mut out = vec![Kind::Text; lines.len()];
    let mut i = 0;
    // Front matter.
    if lines.first().is_some_and(|l| l.trim_end() == "---")
        && let Some(end) = lines.iter().skip(1).position(|l| l.trim_end() == "---")
    {
        for k in out.iter_mut().take(end + 2) {
            *k = Kind::Verbatim;
        }
        i = end + 2;
    }
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim_start();
        if t.is_empty() {
            out[i] = Kind::Blank;
            i += 1;
            continue;
        }
        let fence = ["```", "~~~"].into_iter().find(|f| t.starts_with(f));
        if let Some(f) = fence {
            out[i] = Kind::Verbatim;
            let mut j = i + 1;
            while j < lines.len() && !lines[j].trim_start().starts_with(f) {
                out[j] = Kind::Verbatim;
                j += 1;
            }
            if j < lines.len() {
                out[j] = Kind::Verbatim;
            }
            i = j + 1;
            continue;
        }
        // Indented code (four spaces after a blank line, not in a list).
        if l.starts_with("    ")
            && (i == 0 || out[i - 1] == Kind::Blank || out[i - 1] == Kind::Verbatim)
            && !in_list(lines, i)
        {
            out[i] = Kind::Verbatim;
            i += 1;
            continue;
        }
        // HTML: to the next blank line.
        if t.starts_with('<')
            && t[1..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '!' || c == '/')
        {
            let mut j = i;
            while j < lines.len() && !lines[j].trim().is_empty() {
                out[j] = Kind::Verbatim;
                j += 1;
            }
            i = j;
            continue;
        }
        if crate::outline::atx(l).is_some() {
            out[i] = Kind::Heading;
            i += 1;
            continue;
        }
        let rule = {
            let c: String = t.chars().filter(|c| !c.is_whitespace()).collect();
            c.len() >= 3
                && (c.chars().all(|x| x == '-')
                    || c.chars().all(|x| x == '*')
                    || c.chars().all(|x| x == '_'))
        };
        // A setext underline belongs with its text.
        if rule && i > 0 && out[i - 1] == Kind::Text && t.chars().all(|c| c == '-' || c == ' ') {
            out[i] = Kind::Verbatim;
            out[i - 1] = Kind::Verbatim;
            i += 1;
            continue;
        }
        if t.chars().all(|c| c == '=') && i > 0 && out[i - 1] == Kind::Text {
            out[i] = Kind::Verbatim;
            out[i - 1] = Kind::Verbatim;
            i += 1;
            continue;
        }
        if rule {
            out[i] = Kind::Rule;
            i += 1;
            continue;
        }
        // A table: a header and its delimiter row.
        if l.contains('|')
            && let Some(next) = lines.get(i + 1)
            && Table::parse(&format!("{l}\n{next}"), 0).is_some()
        {
            let mut j = i;
            while j < lines.len() && lines[j].contains('|') && !lines[j].trim().is_empty() {
                out[j] = Kind::Table;
                j += 1;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// Whether line `i` is inside a list item (an item above it, no
/// unindented text between).
fn in_list(lines: &[&str], i: usize) -> bool {
    for l in (0..i).rev() {
        let t = lines[l];
        if t.trim().is_empty() {
            continue;
        }
        if crate::keys::item(t).is_some() {
            return true;
        }
        if !t.starts_with(' ') {
            return false;
        }
    }
    false
}

/// `s` with runs of spaces inside it made one (not in code spans, not
/// its indent).
fn single_spaces(s: &str) -> String {
    let indent = s.len() - s.trim_start().len();
    let mut out = s[..indent].to_string();
    let mut code = false;
    let mut last_space = false;
    for c in s[indent..].chars() {
        if c == '`' {
            code = !code;
        }
        if c == ' ' && !code {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(c);
    }
    out
}

/// A text line's prefix (quote markers, list marker and its box) and
/// the prefix its continuation lines take.
pub(crate) fn prefixes(line: &str) -> (String, String) {
    let indent: String = line.chars().take_while(|c| *c == ' ').collect();
    let rest = &line[indent.len()..];
    // Quote markers.
    let mut q = String::new();
    let mut r = rest;
    while let Some(after) = r.strip_prefix('>') {
        q.push('>');
        r = after;
        if let Some(a) = r.strip_prefix(' ') {
            q.push(' ');
            r = a;
        }
    }
    if !q.is_empty() {
        let p = format!("{indent}{q}");
        let (inner, cont) = prefixes(r);
        return (format!("{p}{inner}"), format!("{p}{cont}"));
    }
    if let Some(it) = crate::keys::item(line) {
        let first: String = line.chars().take(it.content).collect();
        let cont = " ".repeat(it.text_start);
        return (first, cont);
    }
    (indent.clone(), indent)
}

/// Words of `text` filled into lines no longer than `margin` (a word
/// longer than the room goes on a line of its own), the first after
/// `first`, the others after `cont`.
fn fill_words(text: &str, first: &str, cont: &str, margin: usize) -> Vec<String> {
    let words = words(text);
    let mut out = Vec::new();
    let mut line = first.to_string();
    let mut empty = true;
    for w in words {
        let len = line.chars().count() + usize::from(!empty) + w.chars().count();
        if !empty && len > margin {
            out.push(line);
            line = cont.to_string();
            empty = true;
        }
        if !empty {
            line.push(' ');
        }
        line.push_str(&w);
        empty = false;
    }
    out.push(line);
    out
}

/// A text's words, code spans and link destinations kept whole.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut code = false;
    let mut paren = 0i32;
    for c in text.chars() {
        match c {
            '`' => code = !code,
            '(' if !code => paren += 1,
            ')' if !code => paren = (paren - 1).max(0),
            _ => {}
        }
        if c.is_whitespace() && !code && paren == 0 {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A table laid out in `style`.
fn table_text(t: &Table, style: TableStyle) -> String {
    match style {
        TableStyle::Aligned => t.formatted().text,
        TableStyle::Compact | TableStyle::Tight => {
            let pad = if style == TableStyle::Compact {
                " "
            } else {
                ""
            };
            let n = t.columns();
            t.rows
                .iter()
                .enumerate()
                .map(|(r, row)| {
                    let mut l = t.indent.clone();
                    l.push('|');
                    for c in 0..n {
                        let cell = if r == t.delimiter {
                            match t.aligns.get(c).copied().unwrap_or(Align::None) {
                                Align::Left => ":--".to_string(),
                                Align::Right => "--:".to_string(),
                                Align::Center => ":-:".to_string(),
                                Align::None => "---".to_string(),
                            }
                        } else {
                            row.get(c).cloned().unwrap_or_default()
                        };
                        l.push_str(pad);
                        l.push_str(&cell);
                        l.push_str(pad);
                        l.push('|');
                    }
                    l
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}

/// `text` formatted in `style`.
pub fn formatted(text: &str, style: &Style) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let kinds = classify(&lines);
    // Each block: its kind and its lines, formatted.
    let mut blocks: Vec<(Kind, Vec<String>)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let k = kinds[i];
        let mut j = i + 1;
        let joins = |a: Kind, b: Kind| {
            a == b && matches!(a, Kind::Verbatim | Kind::Table | Kind::Text | Kind::Blank)
        };
        while j < lines.len() && joins(k, kinds[j]) {
            j += 1;
        }
        let body: Vec<String> = lines[i..j].iter().map(|s| s.to_string()).collect();
        let body = match k {
            Kind::Heading => body
                .into_iter()
                .map(|l| {
                    if !style.space_after_header {
                        return l.trim_end().to_string();
                    }
                    let (t, level) = crate::outline::atx(&l).unwrap_or((String::new(), 1));
                    let t = if style.space_between_words {
                        single_spaces(&t)
                    } else {
                        t
                    };
                    if t.is_empty() {
                        "#".repeat(level)
                    } else {
                        format!("{} {t}", "#".repeat(level))
                    }
                })
                .collect(),
            Kind::Table if style.format_tables => match Table::parse(&body.join("\n"), 0) {
                Some(t) => table_text(&t, style.table_style)
                    .lines()
                    .map(str::to_string)
                    .collect(),
                None => body,
            },
            Kind::Text => format_text(&body, style),
            _ => body,
        };
        blocks.push((k, body));
        i = j;
    }
    // Blank lines between blocks.
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<Kind> = None;
    let mut pending_blank = 0usize;
    for (k, body) in blocks {
        if k == Kind::Blank {
            pending_blank += body.len();
            continue;
        }
        if let Some(p) = prev {
            let header = p == Kind::Heading || k == Kind::Heading;
            let block = |x: Kind| matches!(x, Kind::Verbatim | Kind::Table | Kind::Rule);
            let indented = body.first().is_some_and(|l| l.starts_with(' '));
            let want = if header {
                style
                    .around_header
                    .max(pending_blank.min(style.around_header))
            } else if (block(p) || block(k)) && !indented {
                style
                    .around_blocks
                    .max(pending_blank.min(style.around_blocks))
            } else {
                pending_blank.min(style.between_paragraphs)
            };
            // Text straight after text stays one paragraph (or a list).
            let want = if !header && pending_blank == 0 && p == Kind::Text && k == Kind::Text {
                0
            } else {
                want
            };
            out.extend(std::iter::repeat_n(String::new(), want));
        }
        out.extend(body);
        prev = Some(k);
        pending_blank = 0;
    }
    let mut s = out.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// Text lines (paragraphs, list items, quotes) formatted: spaces,
/// quotes' arrows, and wrapping.
fn format_text(body: &[String], style: &Style) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut quote_prefix: Option<String> = None;
    for l in body {
        let hard_break = l.ends_with("  ");
        let mut t = l.trim_end().to_string();
        // A quote's `>` with a space after it.
        let indent = t.len() - t.trim_start().len();
        if t[indent..].starts_with('>') {
            let mut fixed = t[..indent].to_string();
            let mut r = &t[indent..];
            while let Some(after) = r.strip_prefix('>') {
                fixed.push('>');
                r = after;
                if style.space_after_quote
                    && !r.is_empty()
                    && !r.starts_with(' ')
                    && !r.starts_with('>')
                {
                    fixed.push(' ');
                }
            }
            fixed.push_str(r);
            t = fixed;
            let (p, _) = prefixes(&t);
            let q: String = p.chars().take_while(|c| *c == '>' || *c == ' ').collect();
            quote_prefix = Some(q);
        } else if let Some(q) = &quote_prefix {
            // A lazy line of the quote: its `>` written.
            if style.quote_arrows && crate::keys::item(&t).is_none() {
                t = format!("{q}{}", t.trim_start());
            }
        }
        // A list marker with one space after it.
        if style.space_after_marker
            && let Some(it) = crate::keys::item(&t)
        {
            let after = it.indent + it.marker_len;
            let spaces = t[after..].chars().take_while(|c| *c == ' ').count();
            if spaces > 1 && spaces < 5 {
                t.replace_range(after..after + spaces, " ");
            }
        }
        if style.space_between_words {
            t = single_spaces(&t);
        }
        if hard_break {
            t.push_str("  ");
        }
        lines.push(t);
    }
    if !style.wrap {
        return lines;
    }
    // Wrapping: each paragraph's lines joined (unless line breaks are
    // kept) and filled to the margin.
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (first, cont) = prefixes(&lines[i]);
        let quoted = first.contains('>');
        if quoted && !style.wrap_quotes {
            out.push(lines[i].clone());
            i += 1;
            continue;
        }
        // This line, and those that go on its paragraph.
        let mut j = i + 1;
        if !style.keep_line_breaks {
            while j < lines.len()
                && !lines[j - 1].ends_with("  ")
                && crate::keys::item(&lines[j]).is_none()
                && prefixes(&lines[j]).1 == cont
            {
                j += 1;
            }
        }
        let mut text = String::new();
        for (n, l) in lines[i..j].iter().enumerate() {
            let p = if n == 0 {
                first.chars().count()
            } else {
                cont.chars().count()
            };
            let body: String = l.chars().skip(p.min(l.chars().count())).collect();
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(body.trim());
        }
        let hard = lines[j - 1].ends_with("  ");
        let mut filled = fill_words(&text, &first, &cont, style.margin);
        if hard && let Some(last) = filled.last_mut() {
            last.push_str("  ");
        }
        out.extend(filled);
        i = j;
    }
    out
}

/// The edits that format `text` (within `range`, bytes, if given): the
/// lines that changed, as one edit.
pub fn format(
    text: &str,
    range: Option<Range<usize>>,
    style: &Style,
) -> Vec<(Range<usize>, String)> {
    let new = formatted(text, style);
    if new == text {
        return Vec::new();
    }
    // The changed part, whole lines.
    let a: Vec<&str> = text.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let post = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let start: usize = a[..pre].iter().map(|l| l.len()).sum();
    let end: usize = text.len() - a[a.len() - post..].iter().map(|l| l.len()).sum::<usize>();
    let replacement: String = b[pre..b.len() - post].concat();
    if let Some(r) = range
        && (r.end < start || r.start > end)
    {
        return Vec::new();
    }
    vec![(start..end, replacement)]
}

/// Fill Paragraph (D-680): the paragraph (or list item, or quote's
/// paragraph) at byte `at` joined and filled to `margin`.
pub fn fill(text: &str, at: usize, margin: usize) -> Option<(Range<usize>, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let kinds = classify(&lines);
    let line = text[..at.min(text.len())].matches('\n').count();
    if kinds.get(line) != Some(&Kind::Text) {
        return None;
    }
    // Up to the item's or paragraph's start, down to its end.
    let mut a = line;
    while a > 0 && kinds[a - 1] == Kind::Text && crate::keys::item(lines[a]).is_none() {
        a -= 1;
    }
    let mut b = line + 1;
    while b < lines.len() && kinds[b] == Kind::Text && crate::keys::item(lines[b]).is_none() {
        b += 1;
    }
    let style = Style {
        margin,
        wrap: true,
        keep_line_breaks: false,
        ..Style::default()
    };
    let body: Vec<String> = lines[a..b].iter().map(|s| s.to_string()).collect();
    let filled = format_text(&body, &style).join("\n");
    let start: usize = lines[..a].iter().map(|l| l.len() + 1).sum();
    let end = start + lines[a..b].join("\n").len();
    (filled != text[start..end]).then_some((start..end, filled))
}

/// The Markdown code style's settings (IntelliJ's Code Style ▸
/// Markdown).
pub const PAGE: &str = "Editor/Code Style/Markdown";

pub fn settings() -> Vec<oxide_workbench::settings::SettingDef> {
    use oxide_workbench::settings::SettingDef;
    let b = |key, title, default, section, help| {
        let mut d = SettingDef::bool(key, title, PAGE, default).help(help);
        d.section = section;
        d
    };
    let n = |key, title, default, min, max, section, help| {
        let mut d = SettingDef::int(key, title, PAGE, default, min, max).help(help);
        d.section = section;
        d
    };
    let mut style = SettingDef::choice(
        "markdown.format.tableStyle",
        "Table style",
        PAGE,
        &[("aligned", "Aligned"), ("compact", "Compact"), ("tight", "Tight")],
        "aligned",
    )
    .help("Aligned pads each cell to its column's width; Compact puts one space either side; Tight none.");
    style.section = "Wrapping";
    vec![
        n(
            "markdown.format.margin",
            "Hard wrap at",
            0,
            0,
            400,
            "Wrapping",
            "The column lines are wrapped at; 0 is the editor's right margin.",
        ),
        b(
            "markdown.format.wrap",
            "Wrap long text",
            false,
            "Wrapping",
            "Reformat Code wraps text longer than the margin, between words.",
        ),
        b(
            "markdown.format.wrapOnTyping",
            "Wrap on typing",
            false,
            "Wrapping",
            "A line is wrapped as you type past the margin.",
        ),
        b(
            "markdown.format.wrapQuotes",
            "Wrap text inside block quotes",
            true,
            "Wrapping",
            "Block quotes' text is wrapped too, each line keeping its `>`.",
        ),
        b(
            "markdown.format.keepLineBreaks",
            "Keep line breaks inside text blocks",
            true,
            "Wrapping",
            "Wrapping only breaks long lines; off, a paragraph's lines are joined and filled again.",
        ),
        b(
            "markdown.format.quoteArrows",
            "Insert block quote arrows",
            true,
            "Wrapping",
            "A quote's lines without `>` (lazy lines) are given one.",
        ),
        b(
            "markdown.format.tables",
            "Format tables",
            true,
            "Wrapping",
            "Reformat Code lines tables up in the table style.",
        ),
        style,
        n(
            "markdown.format.aroundHeader",
            "Around header",
            1,
            0,
            5,
            "Blank Lines",
            "Blank lines before and after a heading.",
        ),
        n(
            "markdown.format.aroundBlocks",
            "Around block elements",
            1,
            0,
            5,
            "Blank Lines",
            "Blank lines around code blocks, tables, rules and HTML.",
        ),
        n(
            "markdown.format.betweenParagraphs",
            "Between paragraphs",
            1,
            0,
            5,
            "Blank Lines",
            "The most blank lines kept between paragraphs.",
        ),
        b(
            "markdown.format.spaceBetweenWords",
            "Between words",
            true,
            "Spaces",
            "One space between words (not in code).",
        ),
        b(
            "markdown.format.spaceAfterHeader",
            "After header symbol",
            true,
            "Spaces",
            "One space after a heading's `#`s.",
        ),
        b(
            "markdown.format.spaceAfterMarker",
            "After list marker",
            true,
            "Spaces",
            "One space after a list item's `-` or `1.`.",
        ),
        b(
            "markdown.format.spaceAfterQuote",
            "After blockquote marker",
            true,
            "Spaces",
            "One space after a quote's `>`.",
        ),
    ]
}

/// The settings the server formats with (`ServerConfig`).
pub fn configure(
    s: &oxide_workbench::settings::Settings,
    server: &mut oxide_workbench::language::LanguageServer,
) {
    let margin = match s.int("markdown.format.margin") {
        0 => s.int("editor.right_margin"),
        m => m,
    };
    let b = |k: &str| s.bool(&format!("markdown.format.{k}"));
    let n = |k: &str| s.int(&format!("markdown.format.{k}"));
    oxide_workbench::language::merge(
        &mut server.settings,
        &serde_json::json!({ "format": {
            "margin": margin,
            "wrap": b("wrap"),
            "wrapOnTyping": b("wrapOnTyping"),
            "wrapQuotes": b("wrapQuotes"),
            "keepLineBreaks": b("keepLineBreaks"),
            "quoteArrows": b("quoteArrows"),
            "tables": b("tables"),
            "tableStyle": s.text("markdown.format.tableStyle"),
            "aroundHeader": n("aroundHeader"),
            "aroundBlocks": n("aroundBlocks"),
            "betweenParagraphs": n("betweenParagraphs"),
            "spaceBetweenWords": b("spaceBetweenWords"),
            "spaceAfterHeader": b("spaceAfterHeader"),
            "spaceAfterMarker": b("spaceAfterMarker"),
            "spaceAfterQuote": b("spaceAfterQuote"),
        } }),
    );
}

/// The margin text is wrapped at, from the settings.
pub fn margin(s: &oxide_workbench::settings::Settings) -> usize {
    match s.int("markdown.format.margin") {
        m if m > 0 => m as usize,
        _ => s.int("editor.right_margin").max(10) as usize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_and_blank_lines() {
        let src = "#   Title\nText   with  spaces.\n\n\n\n##   Next ##\n-   item\n-  two\n>quote\nlazy line\n```\nkeep   this\n```\nAfter.\n";
        let want = "# Title\n\nText with spaces.\n\n## Next\n\n- item\n- two\n> quote\n> lazy line\n\n```\nkeep   this\n```\n\nAfter.\n";
        assert_eq!(formatted(src, &Style::default()), want);
    }

    #[test]
    fn tables_and_front_matter() {
        let src = "---\ntitle:   x\n---\n| a | bb |\n|--|:-:|\n| 1 | 2 |\n";
        assert_eq!(
            formatted(src, &Style::default()),
            "---\ntitle:   x\n---\n\n| a   | bb  |\n|-----|:---:|\n| 1   |  2  |\n"
        );
        let tight = Style {
            table_style: TableStyle::Tight,
            ..Style::default()
        };
        assert!(formatted(src, &tight).contains("|a|bb|\n|---|:-:|\n|1|2|"));
    }

    #[test]
    fn wrapping() {
        let style = Style {
            wrap: true,
            margin: 20,
            ..Style::default()
        };
        assert_eq!(
            formatted("one two three four five six seven\n", &style),
            "one two three four\nfive six seven\n"
        );
        assert_eq!(
            formatted("- alpha beta gamma delta epsilon\n", &style),
            "- alpha beta gamma\n  delta epsilon\n"
        );
        assert_eq!(
            formatted("> alpha beta gamma delta epsilon\n", &style),
            "> alpha beta gamma\n> delta epsilon\n"
        );
    }

    #[test]
    fn fill_paragraph() {
        let text = "# T\n\nshort\nlines here\nto be joined into one\n\nNext.\n";
        let (r, s) = fill(text, 10, 40).unwrap();
        assert_eq!(&text[r.clone()], "short\nlines here\nto be joined into one");
        assert_eq!(s, "short lines here to be joined into one");
        let (_, s) = fill(text, 10, 16).unwrap();
        assert_eq!(s, "short lines here\nto be joined\ninto one");
        assert_eq!(fill(text, 0, 40), None);
    }

    #[test]
    fn edits_are_the_changed_lines() {
        let e = format("a\n\n#  b\n\nc\n", None, &Style::default());
        assert_eq!(e, [(3..8, "# b\n".to_string())]);
    }
}
