//! OxIDE's language server for request files (D-805), run in process
//! (`oxide_lsp::register_in_process`), as IntelliJ's HTTP Client edits
//! them:
//!
//! - **Completion:** `{{` variables (the file's in-place ones, the chosen
//!   environment's, else every environment's, and the dynamic ones), the
//!   methods at the start of a request, header names, and common values
//!   for `Content-Type` and `Accept`.
//! - **Hover:** a variable's value, and where it comes from.
//! - **Go to Declaration:** a variable to its `@name =` line or its
//!   environment file's entry; a `<> file` reference to the response.
//! - **Endpoints** (D-914): a request line's URL completes from the
//!   project's endpoints and goes to its handler (`endpoints.rs`).

use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use oxide_lsp::{path_to_uri, read_message, uri_to_path, write_message};
use serde_json::{Value, json};

use crate::client::env::Environments;
use crate::client::parse::parse;
use crate::client::vars::{DYNAMIC, Resolver, variable_at};

/// The command that starts it.
pub const COMMAND: &str = "oxide-http";

/// Methods offered at a request's start.
const METHODS: &[&str] = &[
    "GET",
    "POST",
    "PUT",
    "PATCH",
    "DELETE",
    "HEAD",
    "OPTIONS",
    "TRACE",
    "CONNECT",
    "WEBSOCKET",
    "GRAPHQL",
];

/// Values offered for `Content-Type` and `Accept`.
const MIME: &[&str] = &[
    "application/json",
    "application/xml",
    "application/x-www-form-urlencoded",
    "multipart/form-data",
    "text/plain",
    "text/html",
    "text/xml",
    "text/csv",
    "application/octet-stream",
    "application/graphql",
    "*/*",
];

/// Serve one client until it says `exit` or its input ends.
pub fn serve(input: Box<dyn Read + Send>, output: Box<dyn Write + Send>) {
    let mut r = BufReader::new(input);
    let mut w = output;
    let mut s = Server::default();
    while let Ok(Some(msg)) = read_message(&mut r) {
        let Some(method) = msg["method"].as_str() else {
            continue;
        };
        if method == "exit" {
            return;
        }
        let answer = s.handle(method, &msg["params"]);
        if let Some(id) = msg.get("id") {
            let reply = match answer {
                Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                None => json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": format!("{method} isn't supported") },
                }),
            };
            if write_message(&mut w, &reply).is_err() {
                return;
            }
        }
    }
}

#[derive(Default)]
pub struct Server {
    root: Option<PathBuf>,
    open: HashMap<PathBuf, String>,
}

impl Server {
    pub fn handle(&mut self, method: &str, p: &Value) -> Option<Value> {
        Some(match method {
            "initialize" => {
                self.root = p["rootUri"].as_str().and_then(uri_to_path);
                json!({
                    "capabilities": {
                        "textDocumentSync": { "openClose": true, "change": 2 },
                        "completionProvider": { "triggerCharacters": ["{", "$", ".", ":", " "] },
                        "hoverProvider": true,
                        "documentFormattingProvider": true,
                        "definitionProvider": true,
                        "semanticTokensProvider": {
                            "legend": { "tokenTypes": TOKEN_TYPES, "tokenModifiers": [] },
                            "full": true,
                        },
                    },
                    "serverInfo": { "name": "OxIDE HTTP Client" },
                })
            }
            "shutdown" => Value::Null,
            "textDocument/didOpen" => {
                if let Some(path) = uri(&p["textDocument"]) {
                    let text = p["textDocument"]["text"].as_str().unwrap_or("").to_string();
                    self.open.insert(path, text);
                }
                return None;
            }
            "textDocument/didChange" => {
                if let Some(path) = uri(&p["textDocument"])
                    && let Some(text) = self.open.get_mut(&path)
                {
                    for c in p["contentChanges"].as_array().into_iter().flatten() {
                        apply_change(text, c);
                    }
                }
                return None;
            }
            "textDocument/didClose" => {
                if let Some(path) = uri(&p["textDocument"]) {
                    self.open.remove(&path);
                }
                return None;
            }
            "textDocument/completion" => {
                let (path, text, at) = self.at(p)?;
                Value::Array(self.complete(&path, &text, at))
            }
            "textDocument/hover" => {
                let (path, text, at) = self.at(p)?;
                self.hover(&path, &text, at).unwrap_or(Value::Null)
            }
            "textDocument/definition" => {
                let (path, text, at) = self.at(p)?;
                self.definition(&path, &text, at).unwrap_or(Value::Null)
            }
            "textDocument/formatting" => {
                let path = uri(&p["textDocument"])?;
                let text = self.open.get(&path)?.clone();
                let new = crate::reformat::reformat(&text);
                if new == text {
                    json!([])
                } else {
                    json!([{ "range": range_json(&text, 0..text.len()), "newText": new }])
                }
            }
            "textDocument/semanticTokens/full" => {
                let (_, text, _) = self.at(p)?;
                json!({ "data": tokens(&text) })
            }
            _ => return None,
        })
    }

    fn at(&self, p: &Value) -> Option<(PathBuf, String, usize)> {
        let path = uri(&p["textDocument"])?;
        let text = match self.open.get(&path) {
            Some(t) => t.clone(),
            None => std::fs::read_to_string(&path).ok()?,
        };
        let at = offset(&text, &p["position"]);
        Some((path, text, at))
    }

    fn root_for(&self, file: &Path) -> PathBuf {
        self.root
            .clone()
            .or_else(|| file.parent().map(Path::to_path_buf))
            .unwrap_or_default()
    }

    /// The environment's variables for `file`: the chosen one's, else
    /// every environment's (each named after its value).
    fn env_vars(&self, file: &Path) -> (Environments, Vec<(String, String)>) {
        let envs = Environments::load(file, Some(&self.root_for(file)));
        let vars = match crate::editor::chosen_env_for(file)
            .or_else(|| crate::editor::chosen_env_in(file, &self.root_for(file)))
        {
            Some(e) => envs.vars(Some(&e)),
            None => {
                let mut all: Vec<(String, String)> = Vec::new();
                // OAuth 2.0's configurations: every environment's, as
                // one `Security` (JSON, for completion's ids).
                let mut auth = serde_json::Map::new();
                for n in envs.names() {
                    for (k, v) in envs.vars(Some(&n)) {
                        if k == "Security" {
                            if let Ok(Value::Object(a)) = serde_json::from_str::<Value>(&v)
                                .map(|v| v.get("Auth").cloned().unwrap_or(Value::Null))
                            {
                                for (id, c) in a {
                                    auth.entry(id).or_insert(c);
                                }
                            }
                            continue;
                        }
                        if !all.iter().any(|(a, _)| *a == k) {
                            all.push((k, format!("{v} ({n})")));
                        }
                    }
                }
                if !auth.is_empty() {
                    all.push(("Security".into(), json!({ "Auth": auth }).to_string()));
                }
                all
            }
        };
        (envs, vars)
    }

    fn complete(&self, path: &Path, text: &str, at: usize) -> Vec<Value> {
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let before = &text[line_start..at];
        // `{{ name`.
        if let Some((range, _)) = variable_at(text, at) {
            let file = parse(text);
            let (_, env) = self.env_vars(path);
            // Variables scripts set: this session's globals (with their
            // values), and the names the file's scripts set.
            let globals = crate::scripts::globals_for_file(path);
            let (set_global, set_request) = crate::scripts::names_set(text);
            let mut scripted: Vec<(String, String)> = globals
                .vars
                .iter()
                .map(|(k, v)| (k.clone(), format!("Global: {}", crate::scripts::as_text(v))))
                .collect();
            scripted.extend(
                set_global
                    .into_iter()
                    .map(|n| (n, "Global variable, set by a script".into())),
            );
            scripted.extend(set_request.into_iter().map(|n| {
                (
                    n,
                    "The request's variable, set by its pre-request script".into(),
                )
            }));
            return crate::client::vars::completions_with(&file, &env, &scripted)
                .into_iter()
                .map(|(name, detail)| {
                    let kind = if name.starts_with('$') { 3 } else { 6 };
                    json!({
                        "label": name,
                        "kind": kind,
                        "detail": detail,
                        "textEdit": { "range": range_json(text, range.clone()), "newText": name },
                    })
                })
                .collect();
        }
        let f = parse(text);
        let line = text[..at].matches('\n').count();
        let in_request = f.request_at_line(line);
        let word_start = line_start + before.len() - before.trim_start().len();
        // A request line's method.
        let is_request_line = in_request.is_none_or(|r| r.method_line >= line);
        // Its URL: the project's endpoints (D-914).
        if is_request_line
            && let Some((method, typed)) = before.trim_start().split_once(' ')
            && !method.is_empty()
            && method.chars().all(|c| c.is_ascii_uppercase())
            && !typed.trim_start().contains(' ')
        {
            let typed = typed.trim_start();
            let start = at - typed.len();
            let all = oxide_workbench::language::endpoints();
            return crate::endpoints::url_completions(&all, method, typed)
                .into_iter()
                .enumerate()
                .map(|(i, (label, url, detail))| {
                    // Matched by the path's words (what the editor takes
                    // as typed), in this method's order.
                    json!({
                        "label": label,
                        "kind": 17,
                        "detail": detail,
                        "filterText": label.trim_start_matches('/'),
                        "sortText": format!("{i:04}"),
                        "textEdit": { "range": range_json(text, start..at), "newText": url },
                    })
                })
                .collect();
        }
        if is_request_line
            && !before.trim_start().contains(' ')
            && !before.trim_start().starts_with(['#', '/', '@', '<', '>'])
        {
            return METHODS
                .iter()
                .map(|m| {
                    json!({
                        "label": m,
                        "kind": 14,
                        "textEdit": { "range": range_json(text, word_start..at), "newText": format!("{m} ") },
                    })
                })
                .collect();
        }
        // Headers: between the request line and the body.
        let Some(r) = in_request else {
            return Vec::new();
        };
        let lines: Vec<&str> = text.split('\n').collect();
        let blank_between =
            (r.method_line + 1..line).any(|l| lines.get(l).is_some_and(|t| t.trim().is_empty()));
        if line <= r.method_line || blank_between {
            return Vec::new();
        }
        match before.split_once(':') {
            None => crate::headers::HEADERS
                .iter()
                .map(|(h, _)| {
                    json!({
                        "label": h,
                        "kind": 10,
                        "documentation": crate::headers::markdown(h)
                            .map(|m| json!({ "kind": "markdown", "value": m })),
                        "textEdit": { "range": range_json(text, word_start..at), "newText": format!("{h}: ") },
                    })
                })
                .collect(),
            Some((name, value)) => {
                let name = name.trim();
                if !name.eq_ignore_ascii_case("content-type") && !name.eq_ignore_ascii_case("accept") {
                    return Vec::new();
                }
                let vstart = at - value.trim_start().len();
                MIME.iter()
                    .map(|m| {
                        json!({
                            "label": m,
                            "kind": 12,
                            "textEdit": { "range": range_json(text, vstart..at), "newText": m },
                        })
                    })
                    .collect()
            }
        }
    }

    /// The `{{name}}` around `at`: its name and range (inside the braces).
    fn variable_around(text: &str, at: usize) -> Option<(String, std::ops::Range<usize>)> {
        let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let le = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let line = &text[ls..le];
        let mut from = 0;
        while let Some(o) = line[from..].find("{{") {
            let open = from + o + 2;
            let close = open + line[open..].find("}}")?;
            if ls + open - 2 <= at && at <= ls + close + 2 {
                let raw = &line[open..close];
                return Some((raw.trim().to_string(), ls + open..ls + close));
            }
            from = close + 2;
        }
        None
    }

    /// A header's name under `at`, in a request's headers: its
    /// documentation.
    fn header_hover(text: &str, at: usize) -> Option<Value> {
        let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let le = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let line = &text[ls..le];
        let colon = line.find(':')?;
        let name = line[..colon].trim();
        let start = ls + line.find(name)?;
        if name.is_empty() || at < start || at > start + name.len() || name.contains(' ') {
            return None;
        }
        let row = text[..at].matches('\n').count();
        let r = parse(text)
            .requests
            .into_iter()
            .find(|r| r.start_line <= row && row < r.end_line)?;
        if row <= r.method_line || !r.headers.iter().any(|(k, _)| k == name) {
            return None;
        }
        Some(json!({
            "contents": { "kind": "markdown", "value": crate::headers::markdown(name)? },
            "range": range_json(text, start..start + name.len()),
        }))
    }

    fn hover(&self, path: &Path, text: &str, at: usize) -> Option<Value> {
        let Some((name, range)) = Self::variable_around(text, at) else {
            return Self::header_hover(text, at);
        };
        let file = parse(text);
        let (envs, _) = self.env_vars(path);
        let chosen = crate::editor::chosen_env_for(path)
            .or_else(|| crate::editor::chosen_env_in(path, &self.root_for(path)));
        let mut lines = Vec::new();
        if let Some(v) = file.vars.iter().find(|v| v.name == name) {
            lines.push(format!("**{name}** = `{}` (in-place variable)", v.value));
        } else if let Some((id_token, id)) = crate::client::oauth::reference(&name) {
            let what = if id_token { "ID token" } else { "access token" };
            lines.push(format!(
                "**{name}**: the OAuth 2.0 {what} of `{id}`, from the environment's `Security.Auth`, acquired when a request first needs it"
            ));
        } else if name.starts_with('$') {
            let d = DYNAMIC
                .iter()
                .find(|(k, _)| name.starts_with(k.split('(').next().unwrap_or(k)))
                .map_or("Dynamic variable", |(_, d)| d);
            lines.push(format!("**{name}**: {d}"));
        }
        for n in envs.names() {
            if let Some((_, v)) = envs.vars(Some(&n)).into_iter().find(|(k, _)| *k == name) {
                let mark = if chosen.as_deref() == Some(n.as_str()) {
                    " (chosen)"
                } else {
                    ""
                };
                lines.push(format!("`{n}`{mark}: `{v}`"));
            }
        }
        let globals = crate::scripts::globals_for_file(path);
        if let Some(v) = globals.vars.get(name.as_str()) {
            lines.push(format!(
                "Global (set by a script): `{}`",
                crate::scripts::as_text(v)
            ));
        }
        let global_vars: Vec<(String, String)> = globals
            .vars
            .iter()
            .map(|(k, v)| (k.clone(), crate::scripts::as_text(v)))
            .collect();
        if lines.is_empty() {
            lines.push(format!("**{name}**: unresolved variable"));
        } else if let Ok(v) =
            Resolver::new(&file, envs.vars(chosen.as_deref()), Resolver::system_env())
                .with_globals(global_vars)
                .resolve(&format!("{{{{{name}}}}}"))
            && !name.starts_with('$')
        {
            lines.push(format!("Resolves to `{v}`"));
        }
        Some(json!({
            "contents": { "kind": "markdown", "value": lines.join("\n\n") },
            "range": range_json(text, range),
        }))
    }

    fn definition(&self, path: &Path, text: &str, at: usize) -> Option<Value> {
        // `<> file`: the response.
        let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let le = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let line = text[ls..le].trim();
        if let Some(name) = line.strip_prefix("<>") {
            let name = name.trim();
            let root = self.root_for(path);
            let target = if name.contains('/') || name.contains('\\') {
                path.parent().unwrap_or(&root).join(name)
            } else {
                crate::run::history_dir(&root)?.join(name)
            };
            return target.is_file().then(|| location_at(&target, 0));
        }
        // A request's URL: its endpoint's handler (D-914).
        if Self::variable_around(text, at).is_none()
            && let Some((method, url)) = crate::endpoints::request_line(line)
        {
            let all = oxide_workbench::language::endpoints();
            return crate::endpoints::handler_for(&all, method, url)
                .map(|(f, l)| location_at(&f, l as usize));
        }
        let (name, _) = Self::variable_around(text, at)?;
        let file = parse(text);
        if let Some(v) = file.vars.iter().find(|v| v.name == name) {
            return Some(location_at(path, v.line));
        }
        let (envs, _) = self.env_vars(path);
        let quoted = format!("\"{name}\"");
        let chosen = crate::editor::chosen_env_for(path)
            .or_else(|| crate::editor::chosen_env_in(path, &self.root_for(path)));
        let mut found = Vec::new();
        for f in envs.files() {
            let Ok(t) = std::fs::read_to_string(&f) else {
                continue;
            };
            // The chosen environment's entry, else any.
            let mut env_at: Option<(usize, String)> = None;
            for (i, l) in t.lines().enumerate() {
                let trimmed = l.trim_start();
                let depth_one = l.len() - trimmed.len() <= 2;
                if depth_one && trimmed.starts_with('"') && trimmed.trim_end().ends_with('{') {
                    env_at = Some((i, trimmed.split('"').nth(1).unwrap_or("").to_string()));
                }
                if trimmed.starts_with(&quoted) {
                    let in_chosen = env_at.as_ref().map(|(_, n)| n) == chosen.as_ref();
                    found.push((in_chosen, location_at(&f, i)));
                }
            }
        }
        found.sort_by_key(|(c, _)| !*c);
        found.into_iter().next().map(|(_, l)| l)
    }
}

/// The semantic tokens' types: `<>` references, and scripts' JavaScript
/// (D-830; the grammar doesn't read scripts).
pub const TOKEN_TYPES: &[&str] = &[
    "responseReference",
    "keyword",
    "string",
    "number",
    "function",
    "property",
    "variable",
    "scriptComment",
];

/// The file's semantic tokens: references and scripts, in order.
pub fn tokens(text: &str) -> Vec<u32> {
    // (line, UTF-16 column, length, type), absolute.
    let mut all: Vec<(u32, u32, u32, u32)> = Vec::new();
    let refs = reference_tokens(text);
    let (mut line, mut col) = (0u32, 0u32);
    for t in refs.chunks(5) {
        if t[0] > 0 {
            col = 0;
        }
        line += t[0];
        col += t[1];
        all.push((line, col, t[2], t[3]));
    }
    all.extend(script_tokens(text));
    all.sort();
    let mut out = Vec::with_capacity(all.len() * 5);
    let (mut pl, mut pc) = (0u32, 0u32);
    for (l, c, len, ty) in all {
        let dc = if l == pl { c - pc } else { c };
        out.extend([l - pl, dc, len, ty, 0]);
        pl = l;
        pc = c;
    }
    out
}

const JS_KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Scripts' JavaScript as tokens: keywords, strings, numbers, calls,
/// properties, names and comments (absolute line, UTF-16 column, length,
/// type).
fn script_tokens(text: &str) -> Vec<(u32, u32, u32, u32)> {
    use crate::client::parse::Script;
    let f = parse(text);
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let scripts = f.shared.iter().chain(
        f.requests
            .iter()
            .flat_map(|r| r.pre_scripts.iter().chain(&r.handlers)),
    );
    for s in scripts {
        let Script::Inline {
            text: src,
            line,
            column,
        } = s
        else {
            continue;
        };
        // Back to bytes in the line: the column is in chars.
        let first = lines.get(*line).copied().unwrap_or("");
        let start_byte = first
            .char_indices()
            .nth(*column)
            .map_or(first.len(), |(b, _)| b);
        lex_js(src, *line, start_byte, &lines, &mut out);
    }
    out
}

fn lex_js(
    src: &str,
    line0: usize,
    col0: usize,
    lines: &[&str],
    out: &mut Vec<(u32, u32, u32, u32)>,
) {
    let b = src.as_bytes();
    let (mut line, mut line_start) = (line0, 0isize - col0 as isize);
    let mut i = 0;
    let mut prev_dot = false;
    let utf16 = |line: usize, from: usize, to: usize| -> (u32, u32) {
        let l = lines.get(line).copied().unwrap_or("");
        let from = from.min(l.len());
        let to = to.min(l.len());
        let col: usize = l
            .get(..from)
            .unwrap_or("")
            .chars()
            .map(char::len_utf16)
            .sum();
        let len: usize = l
            .get(from..to)
            .unwrap_or("")
            .chars()
            .map(char::len_utf16)
            .sum();
        (col as u32, len as u32)
    };
    // A token from `a` to `e` (bytes in `src`), split at line breaks.
    let push = |a: usize,
                e: usize,
                ty: u32,
                line: usize,
                line_start: isize,
                out: &mut Vec<(u32, u32, u32, u32)>| {
        let (mut l, mut ls, mut x) = (line, line_start, a);
        while x < e {
            let end = src[x..e].find('\n').map_or(e, |n| x + n);
            let (c, len) = utf16(l, (x as isize - ls) as usize, (end as isize - ls) as usize);
            if len > 0 {
                out.push((l as u32, c, len, ty));
            }
            if end < e {
                l += 1;
                ls = end as isize + 1;
            }
            x = end + 1;
        }
    };
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            line_start = i as isize + 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let (s_line, s_ls) = (line, line_start);
        if src[i..].starts_with("//") {
            i = src[i..].find('\n').map_or(b.len(), |n| i + n);
            push(start, i, 7, s_line, s_ls, out);
            continue;
        }
        if src[i..].starts_with("/*") {
            i = src[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            push(start, i, 7, s_line, s_ls, out);
            for (n, ch) in src[start..i].char_indices() {
                if ch == '\n' {
                    line += 1;
                    line_start = (start + n) as isize + 1;
                }
            }
            continue;
        }
        if c == b'"' || c == b'\'' || c == b'`' {
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' {
                    i += 1;
                } else if b[i] == b'\n' && c != b'`' {
                    break;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            push(start, i, 2, s_line, s_ls, out);
            for (n, ch) in src[start..i].char_indices() {
                if ch == '\n' {
                    line += 1;
                    line_start = (start + n) as isize + 1;
                }
            }
            prev_dot = false;
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            push(start, i, 3, s_line, s_ls, out);
            prev_dot = false;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c >= 0x80 {
            while i < b.len()
                && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80)
            {
                i += 1;
            }
            while !src.is_char_boundary(i) {
                i += 1;
            }
            let word = &src[start..i];
            let call = src[i..].trim_start().starts_with('(');
            let ty = if !prev_dot && JS_KEYWORDS.contains(&word) {
                1
            } else if call {
                4
            } else if prev_dot {
                5
            } else {
                6
            };
            push(start, i, ty, s_line, s_ls, out);
            prev_dot = false;
            continue;
        }
        prev_dot = c == b'.';
        i += 1;
        while !src.is_char_boundary(i) {
            i += 1;
        }
    }
}

/// `<> file` lines as semantic tokens (the grammar reads them as an XML
/// body): each line's file name, as a link (D-801).
pub fn reference_tokens(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut last = 0u32;
    for (i, line) in text.lines().enumerate() {
        let lead = line.len() - line.trim_start().len();
        let Some(rest) = line[lead..].strip_prefix("<>") else {
            continue;
        };
        let name = rest.trim();
        if name.is_empty() {
            continue;
        }
        let start = line.len() - rest.trim_start().len();
        let col: usize = line[..start].chars().map(char::len_utf16).sum();
        let len: usize = name.chars().map(char::len_utf16).sum();
        out.extend([i as u32 - last, col as u32, len as u32, 0, 0]);
        last = i as u32;
    }
    out
}

fn uri(doc: &Value) -> Option<PathBuf> {
    uri_to_path(doc["uri"].as_str()?)
}

fn location_at(path: &Path, line: usize) -> Value {
    json!({
        "uri": path_to_uri(path),
        "range": {
            "start": { "line": line, "character": 0 },
            "end": { "line": line, "character": 0 },
        },
    })
}

/// Byte offset of an LSP position (line, UTF-16 column), clamped.
fn offset(text: &str, pos: &Value) -> usize {
    let line = pos["line"].as_u64().unwrap_or(0) as usize;
    let col = pos["character"].as_u64().unwrap_or(0) as usize;
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let mut units = 0;
    for (i, c) in text[start..end].char_indices() {
        if units >= col {
            return start + i;
        }
        units += c.len_utf16();
    }
    end
}

/// The LSP position of byte `at`.
fn position(text: &str, at: usize) -> Value {
    let at = at.min(text.len());
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..line_start].matches('\n').count();
    let col: usize = text[line_start..at].chars().map(char::len_utf16).sum();
    json!({ "line": line, "character": col })
}

fn range_json(text: &str, r: std::ops::Range<usize>) -> Value {
    json!({ "start": position(text, r.start), "end": position(text, r.end) })
}

fn apply_change(text: &mut String, c: &Value) {
    let new = c["text"].as_str().unwrap_or("");
    match c.get("range") {
        Some(r) => {
            let a = offset(text, &r["start"]);
            let b = offset(text, &r["end"]).max(a);
            text.replace_range(a..b, new);
        }
        None => *text = new.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, needle: &str, k: usize) -> Value {
        position(text, text.find(needle).unwrap() + k)
    }

    fn open(s: &mut Server, path: &Path, text: &str) -> Value {
        s.handle(
            "textDocument/didOpen",
            &json!({ "textDocument": { "uri": path_to_uri(path), "text": text } }),
        );
        json!({ "uri": path_to_uri(path) })
    }

    fn labels(v: &Value) -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn response_references_are_tokens() {
        let t = "GET http://x/\n\n<> b.json\n<> a.json\n";
        assert_eq!(reference_tokens(t), [2, 3, 6, 0, 0, 1, 3, 6, 0, 0]);
    }

    /// Scripts' JavaScript is coloured by semantic tokens (D-830): the
    /// grammar doesn't read scripts.
    #[test]
    fn scripts_are_tokens() {
        let t = "GET http://x/\n\n> {%\n  const s = \"a\"; // note\n  client.log(s.length, 1);\n%}\n<> b.json\n";
        let data = tokens(t);
        let mut abs = Vec::new();
        let (mut l, mut c) = (0, 0);
        for k in data.chunks(5) {
            if k[0] > 0 {
                c = 0;
            }
            l += k[0];
            c += k[1];
            abs.push((l, c, k[2], TOKEN_TYPES[k[3] as usize]));
        }
        assert_eq!(
            abs,
            [
                (3, 2, 5, "keyword"),
                (3, 8, 1, "variable"),
                (3, 12, 3, "string"),
                (3, 17, 7, "scriptComment"),
                (4, 2, 6, "variable"),
                (4, 9, 3, "function"),
                (4, 13, 1, "variable"),
                (4, 15, 6, "property"),
                (4, 23, 1, "number"),
                (6, 3, 6, "responseReference"),
            ]
        );
    }

    /// A header's documentation on hover and in completion, Reformat
    /// Code, and `$auth.token` offered from the environment.
    #[test]
    fn header_docs_formatting_and_auth_completion() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-http-server-docs-{}",
            format!("{}-{:?}", std::process::id(), std::thread::current().id())
                .replace(|c: char| !c.is_ascii_digit(), "")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("http-client.env.json"),
            r#"{"dev": {"Security": {"Auth": {"api": {"Token URL": "t", "Grant Type": "Client Credentials"}}}}}"#,
        )
        .unwrap();
        let path = dir.join("a.http");
        let mut s = Server::default();
        s.handle("initialize", &json!({ "rootUri": path_to_uri(&dir) }));
        let text = "GET   http://x/a\nAccept:application/json\nAuthorization: Bearer {{$a}}\n";
        let doc = open(&mut s, &path, text);
        let h = s
            .handle(
                "textDocument/hover",
                &json!({ "textDocument": doc, "position": at(text, "Accept", 2) }),
            )
            .unwrap();
        let shown = h["contents"]["value"].as_str().unwrap();
        assert!(
            shown.contains("**Accept**") && shown.contains("developer.mozilla.org"),
            "{shown}"
        );
        let c = s
            .handle(
                "textDocument/completion",
                &json!({ "textDocument": doc, "position": at(text, "{{$a", 4) }),
            )
            .unwrap();
        let vars = labels(&c);
        assert!(
            vars.contains(&"$auth.token(\"api\")".to_string()),
            "{vars:?}"
        );
        assert!(!vars.contains(&"Security".to_string()), "{vars:?}");
        let f = s
            .handle("textDocument/formatting", &json!({ "textDocument": doc }))
            .unwrap();
        assert_eq!(
            f[0]["newText"],
            "GET http://x/a\nAccept: application/json\nAuthorization: Bearer {{$a}}\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completes_variables_methods_headers_and_values() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-http-server-{}",
            format!("{}-{:?}", std::process::id(), std::thread::current().id())
                .replace(|c: char| !c.is_ascii_digit(), "")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("http-client.env.json"),
            "{\n  \"dev\": {\n    \"host\": \"http://localhost\"\n  }\n}\n",
        )
        .unwrap();
        let path = dir.join("a.http");
        let mut s = Server::default();
        s.handle("initialize", &json!({ "rootUri": path_to_uri(&dir) }));
        let text = "@token = abc\n\nGET {{ho}}/x\nAccept: \nCon\n\n###\nPO";
        let doc = open(&mut s, &path, text);
        let c = |s: &mut Server, pos: Value| {
            s.handle(
                "textDocument/completion",
                &json!({ "textDocument": doc, "position": pos }),
            )
            .unwrap()
        };
        let vars = labels(&c(&mut s, at(text, "{{ho", 4)));
        assert!(vars.contains(&"token".to_string()), "{vars:?}");
        assert!(vars.contains(&"host".to_string()), "{vars:?}");
        assert!(vars.contains(&"$uuid".to_string()), "{vars:?}");
        let mime = labels(&c(&mut s, at(text, "Accept: ", 8)));
        assert!(mime.contains(&"application/json".to_string()), "{mime:?}");
        let headers = labels(&c(&mut s, at(text, "Con\n", 3)));
        assert!(headers.contains(&"Content-Type".to_string()), "{headers:?}");
        let methods = labels(&c(&mut s, at(text, "\nPO", 3)));
        assert!(methods.contains(&"POST".to_string()), "{methods:?}");
        // Hover and Go to Declaration.
        let text2 = "@token = abc\n\nGET {{host}}/x?t={{token}}\n";
        let doc = open(&mut s, &path, text2);
        let h = s
            .handle(
                "textDocument/hover",
                &json!({ "textDocument": doc, "position": at(text2, "{{host", 3) }),
            )
            .unwrap();
        let shown = h["contents"]["value"].as_str().unwrap();
        assert!(shown.contains("`dev`: `http://localhost`"), "{shown}");
        let d = s
            .handle(
                "textDocument/definition",
                &json!({ "textDocument": doc, "position": at(text2, "{{token", 3) }),
            )
            .unwrap();
        assert_eq!(d["range"]["start"]["line"], 0);
        let d = s
            .handle(
                "textDocument/definition",
                &json!({ "textDocument": doc, "position": at(text2, "{{host", 3) }),
            )
            .unwrap();
        assert!(d["uri"].as_str().unwrap().ends_with("http-client.env.json"));
        assert_eq!(d["range"]["start"]["line"], 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
