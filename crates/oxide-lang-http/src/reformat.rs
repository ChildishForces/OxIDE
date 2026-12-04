//! Reformat Code for request files (S26, IntelliJ's HTTP Request code
//! style): in-place variables as `@name = value`; a request line's method,
//! URL and version one space apart; headers as `Name: value`; a blank
//! line before each `###`; JSON bodies indented two spaces (written
//! again token by token, so the keys' order and `{{variables}}` used as
//! values stay); trailing spaces dropped outside bodies. Comments,
//! scripts' text and other bodies are otherwise left as they are.

use crate::client::parse::parse;

/// The file's text, reformatted.
pub fn reformat(text: &str) -> String {
    let file = parse(text);
    let lines: Vec<&str> = text.split('\n').collect();
    // What each line is.
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Other,
        RequestLine,
        Continuation,
        Header,
        Body,
    }
    let mut kinds = vec![Kind::Other; lines.len()];
    // A request's JSON body: its lines, to indent again.
    let mut json_bodies: Vec<(usize, usize)> = Vec::new();
    for r in &file.requests {
        let mut i = r.method_line;
        if i >= lines.len() {
            continue;
        }
        kinds[i] = Kind::RequestLine;
        i += 1;
        while i < r.end_line.min(lines.len()) {
            let l = lines[i];
            if l.trim().is_empty() {
                break;
            }
            if l.starts_with([' ', '\t']) && kinds[i - 1] != Kind::Header {
                kinds[i] = Kind::Continuation;
            } else if l.trim_start().starts_with(['#']) || l.trim_start().starts_with("//") {
                // A comment among the headers.
            } else if l.contains(':') && !l.trim_start().starts_with(['<', '>']) {
                kinds[i] = Kind::Header;
            } else {
                break;
            }
            i += 1;
        }
        // The body: after the blank line, up to a script, a response
        // reference, a redirect or the next request.
        while i < r.end_line.min(lines.len()) && lines[i].trim().is_empty() {
            i += 1;
        }
        let body_start = i;
        while i < r.end_line.min(lines.len()) {
            let t = lines[i].trim_start();
            if t.starts_with("> ")
                || t.starts_with(">{%")
                || t.starts_with("<>")
                || t.starts_with(">>")
                || t.starts_with("###")
            {
                break;
            }
            kinds[i] = Kind::Body;
            i += 1;
        }
        let mut body_end = i;
        while body_end > body_start && lines[body_end - 1].trim().is_empty() {
            body_end -= 1;
        }
        let json = r.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("content-type") && v.to_ascii_lowercase().contains("json")
        });
        let first = lines.get(body_start).map(|l| l.trim_start()).unwrap_or("");
        if json && body_end > body_start && (first.starts_with('{') || first.starts_with('[')) {
            json_bodies.push((body_start, body_end));
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        if let Some(&(s, e)) = json_bodies.iter().find(|(s, _)| *s == i) {
            let body = lines[s..e].join("\n");
            match reindent_json(&body) {
                Some(j) => out.extend(j.split('\n').map(str::to_string)),
                None => out.extend(lines[s..e].iter().map(|l| l.to_string())),
            }
            i = e;
            continue;
        }
        let l = lines[i];
        let line = match kinds[i] {
            Kind::Body => l.to_string(),
            Kind::RequestLine => l.split_whitespace().collect::<Vec<_>>().join(" "),
            Kind::Continuation => format!("    {}", l.trim()),
            Kind::Header => {
                let (k, v) = l.split_once(':').unwrap_or((l, ""));
                format!("{}: {}", k.trim(), v.trim())
            }
            Kind::Other => {
                let t = l.trim_end();
                if t.starts_with("###") && out.last().is_some_and(|p| !p.trim().is_empty()) {
                    out.push(String::new());
                }
                match t.strip_prefix('@').and_then(|r| r.split_once('=')) {
                    Some((name, value))
                        if !name.trim().is_empty()
                            && name
                                .trim()
                                .chars()
                                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) =>
                    {
                        format!("@{} = {}", name.trim(), value.trim())
                    }
                    _ => t.to_string(),
                }
            }
        };
        out.push(line);
        i += 1;
    }
    out.join("\n")
}

/// JSON written again with two-space indents, token by token (keys keep
/// their order; `{{variables}}` stay as they are). `None` when the
/// brackets don't balance (not JSON: left alone).
pub fn reindent_json(text: &str) -> Option<String> {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut depth: Vec<char> = Vec::new();
    let mut i = 0;
    let nl = |out: &mut String, d: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(d));
    };
    while i < c.len() {
        let ch = c[i];
        match ch {
            '"' => {
                let start = i;
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i >= c.len() {
                    return None;
                }
                out.extend(&c[start..=i]);
            }
            '{' if c.get(i + 1) == Some(&'{') => {
                // A variable: as written.
                let rest: String = c[i..].iter().collect();
                let end = rest.find("}}")? + 2;
                out.push_str(&rest[..end]);
                i += rest[..end].chars().count() - 1;
            }
            '{' | '[' => {
                let close = if ch == '{' { '}' } else { ']' };
                let mut j = i + 1;
                while j < c.len() && c[j].is_whitespace() {
                    j += 1;
                }
                if c.get(j) == Some(&close) {
                    out.push(ch);
                    out.push(close);
                    i = j;
                } else {
                    out.push(ch);
                    depth.push(close);
                    nl(&mut out, depth.len());
                }
            }
            '}' | ']' => {
                if depth.pop() != Some(ch) {
                    return None;
                }
                nl(&mut out, depth.len());
                out.push(ch);
            }
            ',' => {
                out.push(',');
                nl(&mut out, depth.len());
            }
            ':' => out.push_str(": "),
            c2 if c2.is_whitespace() => {}
            _ => out.push(ch),
        }
        i += 1;
    }
    depth.is_empty().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_reformatted() {
        let text = "@host=http://x   \n### One\nGET   {{host}}/a    HTTP/1.1\nAccept:application/json\n  X-Two :  2  \n\n> {%\n  client.log(1)   \n%}\n### Two\nPOST {{host}}/b\nContent-Type: application/json\n\n{\"b\":[1,{\"c\":{{id}}}],\"a\":{}}\n";
        assert_eq!(
            reformat(text),
            "@host = http://x\n\n### One\nGET {{host}}/a HTTP/1.1\nAccept: application/json\nX-Two: 2\n\n> {%\n  client.log(1)\n%}\n\n### Two\nPOST {{host}}/b\nContent-Type: application/json\n\n{\n  \"b\": [\n    1,\n    {\n      \"c\": {{id}}\n    }\n  ],\n  \"a\": {}\n}\n"
        );
        // Again: nothing changes.
        let once = reformat(text);
        assert_eq!(reformat(&once), once);
    }

    #[test]
    fn json_kept_when_not_balanced() {
        assert_eq!(reindent_json("{\"a\": [1}"), None);
        assert_eq!(
            reindent_json("{\"a:b\": \"x, y\"}").unwrap(),
            "{\n  \"a:b\": \"x, y\"\n}"
        );
    }
}
