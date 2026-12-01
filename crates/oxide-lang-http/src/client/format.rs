//! Showing a response as IntelliJ's HTTP Client does: its body by its
//! content type (JSON, XML, HTML, text, or bytes), formatted; and the
//! summary line under it
//! (`Response code: 200 (OK); Time: 512ms (512 ms); Content length: 289 bytes (289 B)`).

use std::time::Duration;

/// What a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Json,
    Xml,
    Html,
    Text,
    Binary,
}

/// A body's kind from its content type, else from what it starts with.
pub fn kind(content_type: Option<&str>, body: &[u8]) -> BodyKind {
    let ct = content_type
        .map(|c| {
            c.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if ct.contains("json") {
        return BodyKind::Json;
    }
    if ct.contains("html") {
        return BodyKind::Html;
    }
    if ct.contains("xml") {
        return BodyKind::Xml;
    }
    if ct.starts_with("text/") || ct.contains("javascript") || ct.contains("x-www-form-urlencoded")
    {
        return BodyKind::Text;
    }
    let Ok(text) = std::str::from_utf8(body) else {
        return BodyKind::Binary;
    };
    if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return BodyKind::Binary;
    }
    let t = text.trim_start();
    if (t.starts_with('{') || t.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(t).is_ok()
    {
        return BodyKind::Json;
    }
    let lower = t.get(..15).unwrap_or(t).to_ascii_lowercase();
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        return BodyKind::Html;
    }
    if t.starts_with('<') {
        return BodyKind::Xml;
    }
    if ct.is_empty() || ct.starts_with("application/octet") {
        return if ct.is_empty() {
            BodyKind::Text
        } else {
            BodyKind::Binary
        };
    }
    BodyKind::Text
}

/// The extension a response file of this kind gets.
pub fn extension(kind: BodyKind) -> &'static str {
    match kind {
        BodyKind::Json => "json",
        BodyKind::Xml => "xml",
        BodyKind::Html => "html",
        BodyKind::Text => "txt",
        BodyKind::Binary => "bin",
    }
}

/// The body as shown: formatted when it's JSON, XML or HTML (left as it
/// is when it doesn't read as one).
pub fn pretty(kind: BodyKind, text: &str) -> String {
    match kind {
        BodyKind::Json => pretty_json(text).unwrap_or_else(|| text.to_string()),
        BodyKind::Xml => pretty_markup(text, false).unwrap_or_else(|| text.to_string()),
        BodyKind::Html => pretty_markup(text, true).unwrap_or_else(|| text.to_string()),
        _ => text.to_string(),
    }
}

/// JSON indented by two spaces, its keys in their order.
pub fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(text).ok()?;
    let mut out = String::with_capacity(text.len() * 2);
    let mut indent = 0usize;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let newline = |out: &mut String, indent: usize| {
        out.push('\n');
        for _ in 0..indent {
            out.push_str("  ");
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                out.push('"');
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        out.push(chars[i + 1]);
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        break;
                    }
                    i += 1;
                }
            }
            '{' | '[' => {
                let close = if c == '{' { '}' } else { ']' };
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if chars.get(j) == Some(&close) {
                    out.push(c);
                    out.push(close);
                    i = j;
                } else {
                    out.push(c);
                    indent += 1;
                    newline(&mut out, indent);
                }
            }
            '}' | ']' => {
                indent = indent.saturating_sub(1);
                newline(&mut out, indent);
                out.push(c);
            }
            ',' => {
                out.push(',');
                newline(&mut out, indent);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
        i += 1;
    }
    Some(out)
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
const RAW: &[&str] = &["script", "style", "pre", "textarea"];

enum Tok<'a> {
    Open(&'a str, String),
    Close(&'a str, String),
    /// A self-closed or void element, a comment, a declaration.
    Single(&'a str),
    Text(&'a str),
}

fn tag_name(tag: &str) -> String {
    tag.trim_start_matches(['<', '/'])
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn tokens(text: &str, html: bool) -> Option<Vec<Tok<'_>>> {
    let mut out = Vec::new();
    let mut i = 0;
    let b = text.as_bytes();
    // Lower-cased once (ASCII: the same offsets), for raw elements'
    // closing tags: never once per element, which grew with the square
    // of the body.
    let mut lower: Option<String> = None;
    while i < text.len() {
        if b[i] == b'<' {
            let end = if text[i..].starts_with("<!--") {
                text[i..].find("-->").map(|e| i + e + 3)?
            } else if text[i..].starts_with("<![CDATA[") {
                text[i..].find("]]>").map(|e| i + e + 3)?
            } else {
                text[i..].find('>').map(|e| i + e + 1)?
            };
            let tag = &text[i..end];
            let name = tag_name(tag);
            if tag.starts_with("</") {
                out.push(Tok::Close(tag, name));
            } else if tag.starts_with("<!")
                || tag.starts_with("<?")
                || tag.ends_with("/>")
                || (html && VOID.contains(&name.as_str()))
            {
                out.push(Tok::Single(tag));
            } else {
                // Raw content kept as it is, to its closing tag.
                if html && RAW.contains(&name.as_str()) {
                    let close = format!("</{name}");
                    let lower = lower.get_or_insert_with(|| text.to_ascii_lowercase());
                    let c = lower[end..].find(&close)?;
                    let ce = text[end + c..].find('>').map(|e| end + c + e + 1)?;
                    out.push(Tok::Single(&text[i..ce]));
                    i = ce;
                    continue;
                }
                out.push(Tok::Open(tag, name));
            }
            i = end;
        } else {
            let end = text[i..].find('<').map_or(text.len(), |e| i + e);
            out.push(Tok::Text(&text[i..end]));
            i = end;
        }
    }
    Some(out)
}

/// XML or HTML, an element a line, indented by two spaces; an element
/// holding only text stays on its line. `None` when the tags don't
/// balance.
pub fn pretty_markup(text: &str, html: bool) -> Option<String> {
    let toks = tokens(text, html)?;
    let mut out = String::new();
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    let line = |out: &mut String, depth: usize, s: &str| {
        if !out.is_empty() {
            out.push('\n');
        }
        for _ in 0..depth {
            out.push_str("  ");
        }
        out.push_str(s);
    };
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(tag, name) => {
                // `<a>text</a>` on one line.
                if let (Some(Tok::Text(t)), Some(Tok::Close(c, cn))) =
                    (toks.get(i + 1), toks.get(i + 2))
                    && cn == name
                {
                    line(&mut out, stack.len(), &format!("{tag}{}{c}", t.trim()));
                    i += 3;
                    continue;
                }
                if let Some(Tok::Close(c, cn)) = toks.get(i + 1)
                    && cn == name
                {
                    line(&mut out, stack.len(), &format!("{tag}{c}"));
                    i += 2;
                    continue;
                }
                line(&mut out, stack.len(), tag);
                stack.push(name.clone());
            }
            Tok::Close(tag, name) => {
                // HTML may leave elements open (`<p>`, `<li>`): close to
                // the match.
                let at = stack.iter().rposition(|s| s == name)?;
                if !html && at != stack.len() - 1 {
                    return None;
                }
                stack.truncate(at);
                line(&mut out, stack.len(), tag);
            }
            Tok::Single(tag) => line(&mut out, stack.len(), tag.trim()),
            Tok::Text(t) => {
                let t = t.trim();
                if !t.is_empty() {
                    line(&mut out, stack.len(), t);
                }
            }
        }
        i += 1;
    }
    if !html && !stack.is_empty() {
        return None;
    }
    Some(out)
}

/// A size as IntelliJ writes it (`289 B`, `9.59 kB`, `1.2 MB`: thousands,
/// at most two decimals).
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        return format!("{bytes} B");
    }
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} {}", UNITS[u])
}

/// A duration as IntelliJ writes it (`512 ms`, `1 s 234 ms`, `2 m 5 s`).
pub fn duration(d: Duration) -> String {
    let ms = d.as_millis() as u64;
    if ms < 1000 {
        return format!("{ms} ms");
    }
    let (m, s, rest) = (ms / 60_000, ms / 1000 % 60, ms % 1000);
    let mut parts = Vec::new();
    if m > 0 {
        parts.push(format!("{m} m"));
    }
    if s > 0 {
        parts.push(format!("{s} s"));
    }
    if rest > 0 && m == 0 {
        parts.push(format!("{rest} ms"));
    }
    parts.join(" ")
}

/// The line under a response.
pub fn summary(status: u16, reason: &str, elapsed: Duration, length: u64) -> String {
    let reason = if reason.is_empty() {
        oxide_net::reason(status)
    } else {
        reason
    };
    let code = if reason.is_empty() {
        status.to_string()
    } else {
        format!("{status} ({reason})")
    };
    format!(
        "Response code: {code}; Time: {}ms ({}); Content length: {length} bytes ({})",
        elapsed.as_millis(),
        duration(elapsed),
        size(length)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(
            kind(Some("application/json; charset=utf-8"), b""),
            BodyKind::Json
        );
        assert_eq!(kind(Some("application/problem+json"), b""), BodyKind::Json);
        assert_eq!(kind(Some("text/html"), b""), BodyKind::Html);
        assert_eq!(kind(Some("application/xml"), b""), BodyKind::Xml);
        assert_eq!(kind(Some("text/plain"), b"{}"), BodyKind::Text);
        assert_eq!(kind(None, b"{\"a\":1}"), BodyKind::Json);
        assert_eq!(kind(None, b"<!DOCTYPE html><html></html>"), BodyKind::Html);
        assert_eq!(kind(None, b"<a/>"), BodyKind::Xml);
        assert_eq!(kind(Some("image/png"), &[0x89, 0, 1, 2]), BodyKind::Binary);
        assert_eq!(kind(None, b"hello"), BodyKind::Text);
        assert_eq!(extension(BodyKind::Json), "json");
    }

    #[test]
    fn json_keeps_its_order() {
        assert_eq!(
            pretty(
                BodyKind::Json,
                r#"{"z":1,"a":[1,2,{}],"s":"x,{y}:\"q\"","e":[]}"#
            ),
            "{\n  \"z\": 1,\n  \"a\": [\n    1,\n    2,\n    {}\n  ],\n  \"s\": \"x,{y}:\\\"q\\\"\",\n  \"e\": []\n}"
        );
        assert_eq!(pretty(BodyKind::Json, "{nope"), "{nope");
    }

    #[test]
    fn markup() {
        assert_eq!(
            pretty(
                BodyKind::Xml,
                "<?xml version=\"1.0\"?><a><b>text</b><c/><d><e></e></d></a>"
            ),
            "<?xml version=\"1.0\"?>\n<a>\n  <b>text</b>\n  <c/>\n  <d>\n    <e></e>\n  </d>\n</a>"
        );
        assert_eq!(pretty(BodyKind::Xml, "<a><b></a>"), "<a><b></a>");
        assert_eq!(
            pretty(
                BodyKind::Html,
                "<!DOCTYPE html><html><head><meta charset=utf-8><script>if (a<b) {}</script></head><body><p>Hi<br>there</body></html>"
            ),
            "<!DOCTYPE html>\n<html>\n  <head>\n    <meta charset=utf-8>\n    <script>if (a<b) {}</script>\n  </head>\n  <body>\n    <p>\n      Hi\n      <br>\n      there\n  </body>\n</html>"
        );
    }

    #[test]
    fn summary_line() {
        assert_eq!(
            summary(200, "OK", Duration::from_millis(512), 289),
            "Response code: 200 (OK); Time: 512ms (512 ms); Content length: 289 bytes (289 B)"
        );
        assert_eq!(
            summary(404, "", Duration::from_millis(1234), 9593),
            "Response code: 404 (Not Found); Time: 1234ms (1 s 234 ms); Content length: 9593 bytes (9.59 kB)"
        );
        assert_eq!(size(1_200_000), "1.2 MB");
        assert_eq!(size(2000), "2 kB");
        assert_eq!(duration(Duration::from_secs(125)), "2 m 5 s");
    }
}

#[cfg(test)]
mod scale {
    /// Many raw elements (`<pre>`, `<script>`): formatting takes time in
    /// proportion to the body, not its square (each one lower-cased the
    /// rest of the body: 40,000 took tens of seconds).
    #[test]
    fn raw_elements_format_in_linear_time() {
        let body = format!(
            "<html><body>{}</body></html>",
            "<pre>Some Text</pre><SCRIPT>x()</SCRIPT>".repeat(20_000)
        );
        let t = std::time::Instant::now();
        let out = super::pretty_markup(&body, true).expect("balanced");
        assert!(out.contains("<SCRIPT>x()</SCRIPT>"));
        assert!(
            t.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            t.elapsed()
        );
    }
}
