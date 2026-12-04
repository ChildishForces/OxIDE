//! Reading a request file as IntelliJ's HTTP Client does
//! (exploring-http-syntax): requests separated by `###` (its name after
//! it, or `# @name x`), `#` and `//` comments, `@name = value` in-place
//! variables, the request line (the method may be left out for a GET;
//! indented lines after it continue its URL), headers, then a blank line
//! and the body (in place, or `< file` and `<@ file` lines), response
//! handlers (`> {% %}`, `> file.js`), output redirects (`>> file`,
//! `>>! file`) and response references (`<> file`). Directives are
//! comment tags before the request line (`# @no-redirect`).

/// A request file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HttpFile {
    pub requests: Vec<RequestBlock>,
    /// In-place variables (`@name = value`), in the order written.
    pub vars: Vec<FileVar>,
    /// `={% … %}`: the block every script of the file sees first (its
    /// imports, D-830).
    pub shared: Option<Script>,
}

/// A pre-request or response handler script (D-830): written in place
/// between `{%` and `%}`, or a JavaScript file's path.
#[derive(Clone, Debug, PartialEq)]
pub enum Script {
    /// Its text, and the 0-based line and column (in chars) it starts at.
    Inline {
        text: String,
        line: usize,
        column: usize,
    },
    /// `< ./pre.js`, `> ./handler.js`: the path as written, and its line.
    File { path: String, line: usize },
}

/// An in-place variable: `@name = value`, on 0-based `line`.
#[derive(Clone, Debug, PartialEq)]
pub struct FileVar {
    pub name: String,
    pub value: String,
    pub line: usize,
}

/// A piece of a body: a line or lines written in place, or a file whose
/// contents go there (`< path`; `<@ path` with its `{{variables}}`
/// substituted). Pieces are joined by line breaks.
#[derive(Clone, Debug, PartialEq)]
pub enum BodyPart {
    Text(String),
    File { path: String, substitute: bool },
}

/// The comment tags that change how a request is sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Directives {
    /// `@no-redirect`: answer with the 3xx itself.
    pub no_redirect: bool,
    /// `@no-log`: not kept in the history.
    pub no_log: bool,
    /// `@no-cookie-jar`: cookies received aren't kept.
    pub no_cookie_jar: bool,
    /// `@no-auto-encoding`: the URL sent as written.
    pub no_auto_encoding: bool,
    /// `@timeout N [ms|s|m]`: how long to wait for the next packet.
    pub timeout: Option<std::time::Duration>,
    /// `@connection-timeout N [ms|s|m]`.
    pub connection_timeout: Option<std::time::Duration>,
    /// `@delay N` (milliseconds, or with a unit): waited before sending.
    pub delay: Option<std::time::Duration>,
}

/// One request.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestBlock {
    /// 0-based, among the file's requests.
    pub index: usize,
    /// `# @name x`, else the text after its `###`.
    pub name: Option<String>,
    /// Its section's first line (0-based; its `###` line for any but the
    /// first).
    pub start_line: usize,
    /// The request line: where its ▶ goes.
    pub method_line: usize,
    /// One past its last line (the next `###`, or the end).
    pub end_line: usize,
    pub method: String,
    /// As written, `{{variables}}` and all, continuation lines joined.
    pub url: String,
    pub http_version: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<BodyPart>,
    pub directives: Directives,
    /// `<> file` lines: 0-based line and the file, newest first.
    pub response_refs: Vec<(usize, String)>,
    /// `>> file` (false) or `>>! file` (true: overwrite).
    pub redirect: Option<(String, bool)>,
    /// Whether it has a pre-request or response handler script.
    pub has_scripts: bool,
    /// Its pre-request scripts (`< {% %}`, `< file.js`), in order.
    pub pre_scripts: Vec<Script>,
    /// Its response handlers (`> {% %}`, `> file.js`), in order.
    pub handlers: Vec<Script>,
    /// The last line of its request, headers or body (0-based): where a
    /// response reference goes after.
    pub content_end_line: usize,
}

impl RequestBlock {
    /// What IntelliJ calls it: its name, else `#N` (1-based).
    pub fn title(&self) -> String {
        match &self.name {
            Some(n) => n.clone(),
            None => format!("#{}", self.index + 1),
        }
    }
}

impl HttpFile {
    /// The request whose section holds 0-based `line`.
    pub fn request_at_line(&self, line: usize) -> Option<&RequestBlock> {
        self.requests
            .iter()
            .find(|r| r.start_line <= line && line < r.end_line)
    }

    /// The request called `title` (its name or `#N`).
    pub fn request_named(&self, title: &str) -> Option<&RequestBlock> {
        self.requests.iter().find(|r| r.title() == title)
    }
}

/// Whether a line separates requests.
pub fn is_separator(line: &str) -> bool {
    line.trim_start().starts_with("###")
}

fn comment_body(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with("###") {
        return None;
    }
    t.strip_prefix("//").or_else(|| t.strip_prefix('#'))
}

/// `@name = value` (an in-place variable), not a comment's tag.
fn var_decl(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let rest = t.strip_prefix('@')?;
    let (name, value) = rest.split_once('=')?;
    let name = name.trim();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-.$".contains(c))
    {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}

/// A duration as directives write it: `600`, `500 ms`, `2 m`, `10s`.
pub fn parse_duration(s: &str) -> Option<std::time::Duration> {
    let s = s.trim();
    let digits: String = s
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let n: f64 = digits.parse().ok()?;
    let unit = s[digits.len()..].trim();
    let secs = match unit {
        "" | "s" | "sec" => n,
        "ms" => n / 1000.0,
        "m" | "min" => n * 60.0,
        _ => return None,
    };
    // A number too big for a duration is no duration (never a panic:
    // this runs on each edit).
    std::time::Duration::try_from_secs_f64(secs).ok()
}

/// Whether `word` is a method: upper-case letters (custom ones too,
/// `PROPFIND`), as IntelliJ takes them.
fn is_method(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_uppercase())
}

fn split_request_line(line: &str) -> (String, String, Option<String>) {
    let t = line.trim();
    let (method, rest) = match t.split_once(char::is_whitespace) {
        Some((m, r)) if is_method(m) => (m.to_string(), r.trim()),
        _ if is_method(t) => (t.to_string(), ""),
        _ => ("GET".to_string(), t),
    };
    // `HTTP/2 (Prior Knowledge)` has spaces of its own.
    for v in ["HTTP/2 (Prior Knowledge)", "HTTP/2.0 (Prior Knowledge)"] {
        if let Some(u) = rest.strip_suffix(v)
            && u.ends_with(char::is_whitespace)
        {
            return (method, u.trim().to_string(), Some(v.to_string()));
        }
    }
    let (url, version) = match rest.rsplit_once(char::is_whitespace) {
        Some((u, v)) if v.starts_with("HTTP/") => (u.trim().to_string(), Some(v.to_string())),
        _ => (rest.to_string(), None),
    };
    (method, url, version)
}

/// A line that ends a body: a handler, a redirect or a response
/// reference.
fn ends_body(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("<>")
        || t.starts_with("> ")
        || t.starts_with(">>")
        || t == ">"
        || t.starts_with(">{%")
}

/// Read a request file.
pub fn parse(text: &str) -> HttpFile {
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let mut file = HttpFile::default();
    // Sections: from the start, then each `###`.
    let mut starts = vec![0usize];
    for (i, l) in lines.iter().enumerate() {
        if is_separator(l) && i != 0 {
            starts.push(i);
        }
    }
    for (s, &start) in starts.iter().enumerate() {
        let end = starts.get(s + 1).copied().unwrap_or(lines.len());
        if let Some(r) = section(
            &lines,
            start,
            end,
            &mut file.vars,
            &mut file.shared,
            file.requests.len(),
        ) {
            file.requests.push(r);
        }
    }
    // Repeated names get their place appended (IntelliJ: `name #3`).
    let titles: Vec<Option<String>> = file.requests.iter().map(|r| r.name.clone()).collect();
    for (i, r) in file.requests.iter_mut().enumerate() {
        if let Some(n) = &r.name
            && titles[..i].iter().any(|t| t.as_deref() == Some(n.as_str()))
        {
            r.name = Some(format!("{n} #{}", i + 1));
        }
    }
    file
}

fn section(
    lines: &[&str],
    start: usize,
    end: usize,
    vars: &mut Vec<FileVar>,
    shared: &mut Option<Script>,
    index: usize,
) -> Option<RequestBlock> {
    let mut name = None;
    let mut i = start;
    if is_separator(lines[start]) {
        let after = lines[start].trim_start().trim_start_matches('#').trim();
        if !after.is_empty() {
            name = Some(after.to_string());
        }
        i += 1;
    }
    let mut directives = Directives::default();
    let mut pre_scripts = Vec::new();
    let mut handlers = Vec::new();
    // Before the request line: comments (with tags), variables, blank
    // lines, a pre-request script.
    let method_line = loop {
        if i >= end {
            return None;
        }
        let l = lines[i];
        let t = l.trim();
        if t.is_empty() {
            i += 1;
            continue;
        }
        if let Some(c) = comment_body(l) {
            let c = c.trim();
            if let Some(tag) = c.strip_prefix('@') {
                let (key, value) = match tag.split_once(|ch: char| ch.is_whitespace() || ch == '=')
                {
                    Some((k, v)) => (k, v.trim().trim_start_matches('=').trim()),
                    None => (tag, ""),
                };
                match key {
                    "name" if !value.is_empty() => name = Some(value.to_string()),
                    "no-redirect" => directives.no_redirect = true,
                    "no-log" => directives.no_log = true,
                    "no-cookie-jar" => directives.no_cookie_jar = true,
                    "no-auto-encoding" => directives.no_auto_encoding = true,
                    "timeout" => directives.timeout = parse_duration(value),
                    "connection-timeout" => directives.connection_timeout = parse_duration(value),
                    // IntelliJ's is in milliseconds.
                    "delay" => {
                        directives.delay = match value.parse::<u64>() {
                            Ok(ms) => Some(std::time::Duration::from_millis(ms)),
                            Err(_) => parse_duration(value),
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
            continue;
        }
        if let Some((n, v)) = var_decl(l) {
            vars.push(FileVar {
                name: n,
                value: v,
                line: i,
            });
            i += 1;
            continue;
        }
        if t.starts_with("={%") || t.starts_with("= {%") {
            let (script, next) = read_script(lines, i, end);
            if shared.is_none() {
                *shared = Some(script);
            }
            i = next;
            continue;
        }
        if let Some(rest) = t.strip_prefix('<')
            && !rest.starts_with(['>', '@'])
        {
            let rest = rest.trim_start();
            if rest.starts_with("{%") {
                let (script, next) = read_script(lines, i, end);
                pre_scripts.push(script);
                i = next;
                continue;
            }
            if !rest.is_empty() {
                pre_scripts.push(Script::File {
                    path: rest.to_string(),
                    line: i,
                });
                i += 1;
                continue;
            }
        }
        break i;
    };
    let (method, mut url, mut http_version) = split_request_line(lines[method_line]);
    i = method_line + 1;
    // Indented lines continue the URL (its path and query).
    while i < end && lines[i].starts_with([' ', '\t']) && !lines[i].trim().is_empty() {
        let part = lines[i].trim();
        let (u, v) = match part.rsplit_once(char::is_whitespace) {
            Some((u, v)) if v.starts_with("HTTP/") => (u.trim(), Some(v.to_string())),
            _ if part.starts_with("HTTP/") => ("", Some(part.to_string())),
            _ => (part, None),
        };
        url.push_str(u);
        if v.is_some() {
            http_version = v;
        }
        i += 1;
    }
    let mut content_end = i - 1;
    // Headers, to the first blank line.
    let mut headers = Vec::new();
    while i < end {
        let l = lines[i];
        if l.trim().is_empty() || ends_body(l) {
            break;
        }
        if comment_body(l).is_none()
            && let Some((k, v)) = l.split_once(':')
        {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
        content_end = i;
        i += 1;
    }
    // The body, after the blank line, to a handler, redirect, reference
    // or the section's end; blank lines at its end aren't in it.
    let mut body_lines: Vec<(usize, &str)> = Vec::new();
    if i < end && lines[i].trim().is_empty() {
        i += 1;
        while i < end && !ends_body(lines[i]) {
            body_lines.push((i, lines[i]));
            i += 1;
        }
        while body_lines.last().is_some_and(|(_, l)| l.trim().is_empty()) {
            body_lines.pop();
        }
        // Leading blank lines too.
        while body_lines.first().is_some_and(|(_, l)| l.trim().is_empty()) {
            body_lines.remove(0);
        }
        if let Some((n, _)) = body_lines.last() {
            content_end = *n;
        }
    }
    let mut body: Vec<BodyPart> = Vec::new();
    for (_, l) in &body_lines {
        let t = l.trim_start();
        let file = if let Some(p) = t.strip_prefix("<@") {
            Some((p.trim(), true))
        } else if let Some(p) = t.strip_prefix("< ") {
            (!p.trim_start().starts_with("{%")).then_some((p.trim(), false))
        } else {
            None
        };
        match file {
            Some((p, substitute)) if !p.is_empty() => body.push(BodyPart::File {
                path: p.to_string(),
                substitute,
            }),
            _ => match body.last_mut() {
                Some(BodyPart::Text(s)) => {
                    s.push('\n');
                    s.push_str(l);
                }
                _ => body.push(BodyPart::Text(l.to_string())),
            },
        }
    }
    // After the body: handlers, redirects, references.
    let mut response_refs = Vec::new();
    let mut redirect = None;
    while i < end {
        let t = lines[i].trim();
        if let Some(f) = t.strip_prefix("<>") {
            response_refs.push((i, f.trim().to_string()));
        } else if let Some(p) = t.strip_prefix(">>!") {
            redirect = Some((p.trim().to_string(), true));
        } else if let Some(p) = t.strip_prefix(">>") {
            redirect = Some((p.trim().to_string(), false));
        } else if let Some(h) = t.strip_prefix('>') {
            let h = h.trim_start();
            if h.starts_with("{%") {
                let (script, next) = read_script(lines, i, end);
                handlers.push(script);
                i = next;
                continue;
            }
            if !h.is_empty() {
                handlers.push(Script::File {
                    path: h.to_string(),
                    line: i,
                });
            }
        }
        i += 1;
    }
    Some(RequestBlock {
        index,
        name,
        start_line: start,
        method_line,
        end_line: end,
        method,
        url,
        http_version,
        headers,
        body,
        directives,
        response_refs,
        redirect,
        has_scripts: !pre_scripts.is_empty() || !handlers.is_empty(),
        pre_scripts,
        handlers,
        content_end_line: content_end,
    })
}

/// The `{% … %}` script starting on line `i` (after its `<`, `>` or
/// `=`), and the line after it.
fn read_script(lines: &[&str], i: usize, end: usize) -> (Script, usize) {
    let first = lines[i];
    let open = first.find("{%").map_or(0, |p| p + 2);
    let column = first[..open].chars().count();
    let mut text = String::new();
    let mut j = i;
    while j < end {
        let from = if j == i { open } else { 0 };
        let l = &lines[j][from..];
        if let Some(close) = l.find("%}") {
            text.push_str(&l[..close]);
            return (
                Script::Inline {
                    text,
                    line: i,
                    column,
                },
                j + 1,
            );
        }
        text.push_str(l);
        text.push('\n');
        j += 1;
    }
    (
        Script::Inline {
            text,
            line: i,
            column,
        },
        end,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "@host = http://localhost:8080\n@token = abc\n\n### Get users\nGET {{host}}/users HTTP/1.1\nAccept: application/json\n\n<> 2024-01-02T030405.200.json\n<> 2024-01-01T030405.200.json\n\n###\n# @name make\n// @no-redirect\n# @timeout 2 m\nPOST {{host}}/users\nContent-Type: application/json\n\n{\n  \"name\": \"Ada\"\n}\n\n> {%\n  client.global.set(\"x\", 1);\n%}\n>> out.json\n\n###\nhttps://example.org/plain\n\n### Upload\nPOST /upload\nHost: example.org\nContent-Type: multipart/form-data; boundary=b\n\n--b\nContent-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\n\n< ./a.txt\n--b--\n";

    #[test]
    fn requests_and_their_parts() {
        let f = parse(FILE);
        assert_eq!(f.vars.len(), 2);
        assert_eq!(f.vars[0].name, "host");
        assert_eq!(f.vars[0].value, "http://localhost:8080");
        assert_eq!(f.requests.len(), 4);
        let r = &f.requests[0];
        assert_eq!(r.title(), "Get users");
        assert_eq!(
            (r.method.as_str(), r.url.as_str()),
            ("GET", "{{host}}/users")
        );
        assert_eq!(r.http_version.as_deref(), Some("HTTP/1.1"));
        assert_eq!(r.method_line, 4);
        assert_eq!(
            r.headers,
            vec![("Accept".into(), "application/json".into())]
        );
        assert!(r.body.is_empty());
        assert_eq!(r.response_refs.len(), 2);
        assert_eq!(r.response_refs[0], (7, "2024-01-02T030405.200.json".into()));
        assert_eq!(r.content_end_line, 5);
        let r = &f.requests[1];
        assert_eq!(r.title(), "make");
        assert!(r.directives.no_redirect);
        assert_eq!(
            r.directives.timeout,
            Some(std::time::Duration::from_secs(120))
        );
        assert_eq!(
            r.body,
            vec![BodyPart::Text("{\n  \"name\": \"Ada\"\n}".into())]
        );
        assert!(r.has_scripts);
        assert_eq!(r.redirect, Some(("out.json".into(), false)));
        let r = &f.requests[2];
        assert_eq!(r.title(), "#3");
        assert_eq!(
            (r.method.as_str(), r.url.as_str()),
            ("GET", "https://example.org/plain")
        );
        let r = &f.requests[3];
        assert_eq!(
            r.body,
            vec![
                BodyPart::Text(
                    "--b\nContent-Disposition: form-data; name=\"f\"; filename=\"a.txt\"\n".into()
                ),
                BodyPart::File {
                    path: "./a.txt".into(),
                    substitute: false
                },
                BodyPart::Text("--b--".into()),
            ]
        );
        assert_eq!(f.request_at_line(5).unwrap().index, 0);
        assert_eq!(f.request_named("make").unwrap().index, 1);
    }

    #[test]
    fn continued_urls_files_and_names() {
        let f = parse(
            "GET http://example.com:8080\n    /api\n    /get\n    ?id=123\n    &value=content\n\n###\n# @name = same\nGET /a\n\n###\n# @name same\nPOST /b\n\n<@ ./body.json\n",
        );
        assert_eq!(
            f.requests[0].url,
            "http://example.com:8080/api/get?id=123&value=content"
        );
        assert_eq!(f.requests[1].title(), "same");
        assert_eq!(f.requests[2].title(), "same #3");
        assert_eq!(
            f.requests[2].body,
            vec![BodyPart::File {
                path: "./body.json".into(),
                substitute: true
            }]
        );
    }

    #[test]
    fn sections_without_requests_are_skipped() {
        let f = parse("### only a comment\n# nothing\n\n###\n\n");
        assert!(f.requests.is_empty());
        let f = parse("PROPFIND http://x/\r\nDepth: 1\r\n");
        assert_eq!(f.requests[0].method, "PROPFIND");
        assert_eq!(f.requests[0].headers[0].1, "1");
    }

    /// Scripts are read with where they start (their errors' lines are
    /// the file's): in place or files, before the request or after it,
    /// and the file's shared block.
    #[test]
    fn scripts_and_their_places() {
        let text = "={% import { f } from \"./lib\" %}\n\n###\n< {%\n  request.variables.set(\"id\", 1)\n%}\n< ./pre.js\nGET http://x/{{id}}\n\n> {% client.test(\"ok\", () => {}) %}\n> ./after.js\n";
        let f = parse(text);
        assert_eq!(
            f.shared,
            Some(Script::Inline {
                text: " import { f } from \"./lib\" ".into(),
                line: 0,
                column: 3
            })
        );
        assert_eq!(f.requests.len(), 1);
        let r = &f.requests[0];
        assert_eq!(r.url, "http://x/{{id}}");
        assert_eq!(
            r.pre_scripts,
            vec![
                Script::Inline {
                    text: "\n  request.variables.set(\"id\", 1)\n".into(),
                    line: 3,
                    column: 4
                },
                Script::File {
                    path: "./pre.js".into(),
                    line: 6
                }
            ]
        );
        assert_eq!(
            r.handlers,
            vec![
                Script::Inline {
                    text: " client.test(\"ok\", () => {}) ".into(),
                    line: 9,
                    column: 4
                },
                Script::File {
                    path: "./after.js".into(),
                    line: 10
                }
            ]
        );
        assert!(r.has_scripts);
        assert!(r.body.is_empty());
    }

    #[test]
    fn durations() {
        assert_eq!(
            parse_duration("600"),
            Some(std::time::Duration::from_secs(600))
        );
        assert_eq!(
            parse_duration("500 ms"),
            Some(std::time::Duration::from_millis(500))
        );
        assert_eq!(
            parse_duration("2m"),
            Some(std::time::Duration::from_secs(120))
        );
        assert_eq!(parse_duration("x"), None);
        // Too big for a duration: none, not a panic (parsed on each edit).
        assert_eq!(parse_duration("99999999999999999999999"), None);
        assert_eq!(parse_duration("99999999999999999999999 m"), None);
        assert_eq!(parse_duration(&"9".repeat(400)), None);
        let f = parse(
            "# @timeout 99999999999999999999999 m\n# @connection-timeout 1e9999\nGET http://x\n",
        );
        assert_eq!(f.requests[0].directives.timeout, None);
    }

    /// Whatever is typed, reading the file doesn't panic: every prefix of
    /// a file with every construct, and odd lines.
    #[test]
    fn any_text_parses() {
        let text = "@a = {{b}}\n### x\n# @name n\n< {% client.x %}\nPOST http://h/{{a}}\n  ?q=1 HTTP/1.1\nA: b\n\n<@ ./f\n< ./g\n{\"x\": 1}\n> {%\n x\n%}\n>>! out\n<> 2020.200.json\n###\n> {%\n###\n{%\n%}\n";
        for end in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
            let _ = parse(&text[..end]);
        }
        for odd in [
            "{%",
            "> {%",
            "< {%",
            "###",
            "@",
            "@=",
            "#@timeout",
            "GET",
            " ",
            "\r\n\r\n",
            ">>",
            "<>",
        ] {
            let _ = parse(odd);
        }
    }
}
