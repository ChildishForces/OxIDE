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
    /// Left as it is: code, HTML, front matter, math, setext headings,
    /// and anything other than text inside a quote or list item.
    Verbatim,
    Heading,
    Table,
    Rule,
    /// Text: a paragraph's, a list item's, a quote's.
    Text,
    /// A link reference definition (`[a]: url`): left as it is, spaced
    /// as text (D-681).
    Definition,
}

/// The parser's options for formatting: the preview's, plus TOML front
/// matter and math, which are left as they are.
fn options() -> pulldown_cmark::Options {
    crate::links::options()
        | pulldown_cmark::Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | pulldown_cmark::Options::ENABLE_MATH
}

/// Each line's first byte in `text` (lines as `str::lines` splits them).
fn line_starts(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut o = 0;
    for l in text.split_inclusive('\n') {
        out.push(o);
        o += l.len();
    }
    out
}

/// The lines of `text` and what each is, and whether each is inside a
/// container (a quote, a list item, a footnote), read as the preview
/// reads them (pulldown-cmark's blocks, D-681).
fn classify(text: &str, lines: &[&str]) -> (Vec<Kind>, Vec<bool>) {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let starts = line_starts(text);
    let n = lines.len();
    let line_of = |b: usize| starts.partition_point(|&s| s <= b).saturating_sub(1);
    let span = |r: &Range<usize>| {
        let a = line_of(r.start);
        let b = if r.end > r.start {
            line_of(r.end - 1)
        } else {
            a
        };
        a.min(n)..(b + 1).min(n)
    };
    let mut out: Vec<Kind> = lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                Kind::Blank
            } else {
                Kind::Text
            }
        })
        .collect();
    let mut nested = vec![false; n];
    let mut depth = 0usize;
    // The paragraph open: its range, and whether it holds display math.
    let mut para: Option<(Range<usize>, bool)> = None;
    let mut parser = Parser::new_ext(text, options()).into_offset_iter();
    for (ev, r) in parser.by_ref() {
        let lines_of = span(&r);
        match ev {
            Event::Start(Tag::BlockQuote(_) | Tag::Item | Tag::FootnoteDefinition(_)) => {
                for l in lines_of {
                    nested[l] = true;
                }
                depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::Item | TagEnd::FootnoteDefinition) => {
                depth = depth.saturating_sub(1);
            }
            Event::Start(Tag::Paragraph) => para = Some((r, false)),
            Event::DisplayMath(_) => {
                if let Some(p) = &mut para {
                    p.1 = true;
                }
            }
            Event::End(TagEnd::Paragraph) => {
                if let Some((r, true)) = para.take() {
                    for l in span(&r) {
                        out[l] = Kind::Verbatim;
                    }
                }
            }
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_)) => {
                for l in lines_of {
                    out[l] = Kind::Verbatim;
                }
            }
            Event::Start(Tag::Heading { .. }) => {
                // An ATX heading at the top level; a setext one (two
                // lines) or one in a container is left as it is.
                let one = lines_of.len() == 1;
                for l in lines_of {
                    out[l] = if depth == 0 && one && crate::outline::atx(lines[l]).is_some() {
                        Kind::Heading
                    } else if depth == 0 {
                        Kind::Verbatim
                    } else {
                        Kind::Text
                    };
                }
            }
            Event::Start(Tag::Table(_)) => {
                let first = lines_of.start;
                let parses = depth == 0
                    && lines.get(first + 1).is_some_and(|next| {
                        Table::parse(&format!("{}\n{next}", lines[first]), 0).is_some()
                    });
                for l in lines_of {
                    out[l] = if parses { Kind::Table } else { Kind::Verbatim };
                }
            }
            Event::Rule => {
                for l in lines_of {
                    out[l] = if depth == 0 {
                        Kind::Rule
                    } else {
                        Kind::Verbatim
                    };
                }
            }
            _ => {}
        }
    }
    for (_, def) in parser.reference_definitions().iter() {
        for l in span(&def.span) {
            if out[l] != Kind::Blank {
                out[l] = if nested[l] {
                    Kind::Verbatim
                } else {
                    Kind::Definition
                };
            }
        }
    }
    (out, nested)
}

/// The byte ranges of `s`'s code spans (a run of backticks to the next
/// run of the same length, as CommonMark reads them).
fn code_spans(s: &str) -> Vec<Range<usize>> {
    let b = s.as_bytes();
    let run = |i: usize| b[i..].iter().take_while(|c| **c == b'`').count();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let n = run(i);
        let mut j = i + n;
        let mut close = None;
        while j < b.len() {
            if b[j] == b'`' {
                let m = run(j);
                if m == n {
                    close = Some(j + m);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match close {
            Some(end) => {
                out.push(i..end);
                i = end;
            }
            None => i += n,
        }
    }
    out
}

/// `s` with runs of spaces inside it made one (not in code spans, not
/// its indent).
fn single_spaces(s: &str) -> String {
    let indent = s.len() - s.trim_start().len();
    let code = code_spans(s);
    let mut out = s[..indent].to_string();
    let mut last_space = false;
    for (i, c) in s[indent..].char_indices() {
        let i = i + indent;
        if c == ' ' && !code.iter().any(|r| r.contains(&i)) {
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

/// A text's words, code spans and link destinations kept whole. A
/// destination is a `](` with its `)` after it; a `(` of the text's own
/// is only a character (D-681).
fn words(text: &str) -> Vec<String> {
    let code = code_spans(text);
    // Link destinations: `](` to its matching `)`.
    let mut dests: Vec<Range<usize>> = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b']' && b[i + 1] == b'(' && !code.iter().any(|r| r.contains(&i)) {
            let mut depth = 0i32;
            let mut end = None;
            for (j, c) in b.iter().enumerate().skip(i + 1) {
                match c {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(j);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(e) = end {
                dests.push(i + 1..e + 1);
                i = e + 1;
                continue;
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, c) in text.char_indices() {
        let whole = code.iter().chain(&dests).any(|r| r.contains(&i));
        if c.is_whitespace() && !whole {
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
    let (kinds, nested) = classify(text, &lines);
    // Each block: its kind, its lines, formatted, and whether it's inside
    // a quote or list item.
    let mut blocks: Vec<(Kind, Vec<String>, bool)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let k = kinds[i];
        let mut j = i + 1;
        let joins = |a: Kind, b: Kind| {
            a == b
                && matches!(
                    a,
                    Kind::Verbatim | Kind::Table | Kind::Text | Kind::Blank | Kind::Definition
                )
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
        blocks.push((k, body, nested[i]));
        i = j;
    }
    // Blank lines between blocks.
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<Kind> = None;
    let mut pending_blank = 0usize;
    for (k, body, inside) in blocks {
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
            } else if (block(p) || block(k)) && !indented && !inside {
                style
                    .around_blocks
                    .max(pending_blank.min(style.around_blocks))
            } else {
                // Never none where there was one: that would join two
                // blocks into one (or a quote's code into its text).
                pending_blank
                    .min(style.between_paragraphs)
                    .max(pending_blank.min(1))
            };
            // Text straight after text stays one paragraph (or a list).
            let text = |x: Kind| matches!(x, Kind::Text | Kind::Definition);
            let want = if !header && pending_blank == 0 && text(p) && text(k) {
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
    // Line endings as the text has them, and its last newline only if it
    // had one.
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut s = out.join(eol);
    if !s.is_empty() && text.ends_with('\n') {
        s.push_str(eol);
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

/// The top-level blocks of `text`, as byte ranges (a heading, a
/// paragraph, a whole list or quote, a code block, a definition).
fn top_blocks(text: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser};
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut open = 0;
    let mut parser = Parser::new_ext(text, options()).into_offset_iter();
    for (ev, r) in parser.by_ref() {
        match ev {
            Event::Start(_) => {
                if depth == 0 {
                    open = r.start;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push(open..r.end);
                }
            }
            _ if depth == 0 => out.push(r),
            _ => {}
        }
    }
    out.extend(
        parser
            .reference_definitions()
            .iter()
            .map(|(_, d)| d.span.clone()),
    );
    out
}

/// The changed lines between `old` and `new`, as one edit (bytes of
/// `old`).
fn changed_lines(old: &str, new: &str) -> Option<(Range<usize>, String)> {
    if new == old {
        return None;
    }
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let post = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let start: usize = a[..pre].iter().map(|l| l.len()).sum();
    let end: usize = old.len() - a[a.len() - post..].iter().map(|l| l.len()).sum::<usize>();
    Some((start..end, b[pre..b.len() - post].concat()))
}

/// The edits that format `text`, or within `range` (bytes) the whole
/// top-level blocks it touches and nothing else (D-681): the lines that
/// changed, as one edit.
pub fn format(
    text: &str,
    range: Option<Range<usize>>,
    style: &Style,
) -> Vec<(Range<usize>, String)> {
    let Some(range) = range else {
        return changed_lines(text, &formatted(text, style))
            .into_iter()
            .collect();
    };
    // The blocks the range touches, from their first line's start to
    // their last line's end.
    let touched: Vec<Range<usize>> = top_blocks(text)
        .into_iter()
        .filter(|b| b.start <= range.end && range.start < b.end.max(b.start + 1))
        .collect();
    let (Some(first), Some(last)) = (
        touched.iter().map(|b| b.start).min(),
        touched.iter().map(|b| b.end).max(),
    ) else {
        return Vec::new();
    };
    let start = text[..first].rfind('\n').map_or(0, |i| i + 1);
    let end = if last > start && text[..last].ends_with('\n') {
        last
    } else {
        text[last..].find('\n').map_or(text.len(), |i| last + i + 1)
    };
    let part = &text[start..end];
    changed_lines(part, &formatted(part, style))
        .map(|(r, t)| (start + r.start..start + r.end, t))
        .into_iter()
        .collect()
}

/// Fill Paragraph (D-680): the paragraph (or list item, or quote's
/// paragraph) at byte `at` joined and filled to `margin`.
pub fn fill(text: &str, at: usize, margin: usize) -> Option<(Range<usize>, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let (kinds, _) = classify(text, &lines);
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

    /// Reformat Code never changes code, math, front matter or what the
    /// document means (D-681).
    #[test]
    fn code_and_verbatim_blocks_are_kept() {
        let same = |src: &str| assert_eq!(formatted(src, &Style::default()), src, "{src:?}");
        same("> Example:\n>\n> ```sh\n> echo   a    b\n> ```\n");
        same("- item\n\n      let  x  =  1;\n      foo(   )\n");
        same("````md\n```\nkeep   spaces\n```\n````\n\nafter text\n");
        same("+++\ntitle  =  \"x\"\n+++\n\n# T\n");
        same("$$\na  =  b\n$$\n");
        same("> | a | b |\n> |---|---|\n> | 1 | 2 |\n");
        same("- item\n\n  ```\n  x   y\n  ```\n");
        // A heading in a list item stays in it (its indent kept).
        assert_eq!(
            formatted("- item\n\n  # Heading  in   item\n", &Style::default()),
            "- item\n\n  # Heading in item\n"
        );
        // The text after a long fence is still formatted.
        assert_eq!(
            formatted(
                "````md\n```\nkeep   spaces\n```\n````\n\nafter   text\n",
                &Style::default()
            ),
            "````md\n```\nkeep   spaces\n```\n````\n\nafter text\n"
        );
        // Code spans of two backticks keep their spaces.
        assert_eq!(
            formatted("Use ``a `  b`` then   c.\n", &Style::default()),
            "Use ``a `  b`` then c.\n"
        );
        // Line endings and a missing last newline are kept.
        assert_eq!(
            formatted("# T\r\n\r\ntext   here\r\n", &Style::default()),
            "# T\r\n\r\ntext here\r\n"
        );
        assert_eq!(formatted("# T\n\ntext", &Style::default()), "# T\n\ntext");
        // Formatting twice changes nothing more.
        for d in [
            "# T\n\n- a\n- b\n\n| a | b |\n|-|-|\n| 1 | 2 |\n",
            "> quote\nlazy\n\ntext\n",
        ] {
            let once = formatted(d, &Style::default());
            assert_eq!(formatted(&once, &Style::default()), once);
        }
    }

    /// Link definitions stay a line each, and an unclosed `(` doesn't
    /// glue the rest of a paragraph into one word (D-681).
    #[test]
    fn definitions_and_parens_when_wrapping() {
        let t = "[a]: https://a.example.com\n[b]: https://b.example.com\n";
        assert_eq!(fill(t, 2, 80), None);
        let style = Style {
            wrap: true,
            keep_line_breaks: false,
            margin: 80,
            ..Style::default()
        };
        assert_eq!(formatted(t, &style), t);
        let t2 = "Some text (with an open paren that never closes and then a lot more words.\n";
        let out = formatted(
            t2,
            &Style {
                wrap: true,
                margin: 40,
                ..Style::default()
            },
        );
        assert!(out.lines().all(|l| l.chars().count() <= 40), "{out}");
        // A link's destination is still kept whole.
        assert_eq!(
            words("see [x](a (b) c) end"),
            ["see", "[x](a (b) c)", "end"]
        );
    }

    /// Range formatting formats the blocks the range touches, nothing
    /// else (D-681).
    #[test]
    fn range_formatting_is_its_blocks() {
        let messy = "#  One\ntext   one\n\n\n\n#  Two\ntext   two\n";
        let at = messy.find("text   two").unwrap();
        let e = format(messy, Some(at..at + 4), &Style::default());
        assert_eq!(e, [(at..messy.len(), "text two\n".to_string())]);
        let at = messy.find("#  Two").unwrap();
        let e = format(messy, Some(at..at), &Style::default());
        assert_eq!(e, [(at..at + 7, "# Two\n".to_string())]);
        // Blank lines only: nothing.
        assert!(format(messy, Some(19..20), &Style::default()).is_empty());
    }

    #[test]
    fn edits_are_the_changed_lines() {
        let e = format("a\n\n#  b\n\nc\n", None, &Style::default());
        assert_eq!(e, [(3..8, "# b\n".to_string())]);
    }
}
