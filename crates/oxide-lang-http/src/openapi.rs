//! OpenAPI specifications as endpoints (S26, IntelliJ's OpenAPI
//! completion in request files): `openapi.yaml`, `swagger.json`,
//! `*.openapi.yml` and the like in the project, version 3 or Swagger 2,
//! read for their paths, each path's operations and query parameters, and
//! the server's address. They join the frameworks' endpoints: a request's
//! URL completes from them, Go to Declaration goes to the path in the
//! specification, and the Endpoints window lists them under **OpenAPI**.
//!
//! JSON is read with serde_json; YAML by its indentation, enough for
//! `paths`, `servers` and `parameters` (anchors, flow mappings and
//! multi-document files aren't followed).

use std::path::{Path, PathBuf};

use oxide_workbench::language::{Endpoint, EndpointsContribution};
use serde_json::Value;

const METHODS: &[&str] = &[
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

/// Folders not searched.
const SKIP: &[&str] = &[
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "vendor",
    ".git",
    ".venv",
];
const DEPTH: usize = 5;

/// Whether a file's name says it's a specification.
pub fn is_spec(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let Some((stem, ext)) = n.rsplit_once('.') else {
        return false;
    };
    matches!(ext, "json" | "yaml" | "yml")
        && (stem == "openapi"
            || stem == "swagger"
            || stem.starts_with("openapi.")
            || stem.starts_with("openapi-")
            || stem.starts_with("swagger.")
            || stem.starts_with("swagger-")
            || stem.ends_with(".openapi")
            || stem.ends_with("-openapi")
            || stem.ends_with(".swagger"))
}

fn scan(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < DEPTH && !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                scan(&p, depth + 1, out);
            }
        } else if is_spec(&name) {
            out.push(p);
        }
    }
}

/// The project's specifications' endpoints.
pub fn find(root: &Path) -> Vec<Endpoint> {
    let mut files = Vec::new();
    scan(root, 0, &mut files);
    files.sort();
    let mut out = Vec::new();
    for f in files {
        if let Ok(text) = std::fs::read_to_string(&f) {
            out.extend(endpoints(&f, &text));
        }
    }
    out
}

pub fn contribution() -> EndpointsContribution {
    EndpointsContribution {
        extensions: vec!["json", "yaml", "yml"],
        find,
    }
}

/// An operation read: method, path, query parameters, its line.
struct Op {
    method: String,
    path: String,
    query: Vec<String>,
    line: u32,
}

/// A specification's endpoints.
pub fn endpoints(file: &Path, text: &str) -> Vec<Endpoint> {
    let json = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let (ops, server) = if json {
        read_json(text)
    } else {
        read_yaml(text)
    };
    // The server's address: its scheme and host are the base URL, its
    // path goes before each operation's.
    let (base, prefix) = match server {
        Some(s) => split_server(&s),
        None => (None, String::new()),
    };
    ops.into_iter()
        .map(|o| Endpoint {
            framework: "OpenAPI".into(),
            method: o.method.to_ascii_uppercase(),
            path: format!("{}{}", prefix.trim_end_matches('/'), o.path),
            handler: None,
            file: file.to_path_buf(),
            line: o.line,
            query: o.query,
            base_url: base.clone(),
            route: None,
        })
        .collect()
}

/// `https://api.example.org/v1` → (`https://api.example.org`, `/v1`);
/// a relative one (`/v1`) is a path only. `{variables}` in the host
/// leave it out.
fn split_server(url: &str) -> (Option<String>, String) {
    let url = url.trim();
    let Some(i) = url.find("://") else {
        return (None, url.trim_end_matches('/').to_string());
    };
    let after = &url[i + 3..];
    let (host, path) = match after.find('/') {
        Some(j) => (&url[..i + 3 + j], &after[j..]),
        None => (url, ""),
    };
    let base = (!host.contains('{')).then(|| host.to_string());
    (base, path.trim_end_matches('/').to_string())
}

fn line_of(text: &str, at: usize) -> u32 {
    text[..at.min(text.len())].matches('\n').count() as u32
}

fn query_params(params: Option<&Value>) -> Vec<String> {
    params
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|p| p.get("in").and_then(Value::as_str) == Some("query"))
                .filter_map(|p| p.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn read_json(text: &str) -> (Vec<Op>, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return (Vec::new(), None);
    };
    let server = v
        .pointer("/servers/0/url")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| swagger2_server(&v));
    let Some(paths) = v.get("paths").and_then(Value::as_object) else {
        return (Vec::new(), server);
    };
    let paths_at = text.find("\"paths\"").unwrap_or(0);
    let mut ops = Vec::new();
    for (path, item) in paths {
        let key = format!("\"{}\"", path.replace('/', "\\/"));
        let at = text[paths_at..]
            .find(&format!("\"{path}\""))
            .or_else(|| text[paths_at..].find(&key))
            .map_or(paths_at, |i| paths_at + i);
        let shared = query_params(item.get("parameters"));
        for m in METHODS {
            if let Some(op) = item.get(*m) {
                let mut query = shared.clone();
                for q in query_params(op.get("parameters")) {
                    if !query.contains(&q) {
                        query.push(q);
                    }
                }
                ops.push(Op {
                    method: m.to_string(),
                    path: path.clone(),
                    query,
                    line: line_of(text, at),
                });
            }
        }
    }
    (ops, server)
}

fn swagger2_server(v: &Value) -> Option<String> {
    let host = v.get("host")?.as_str()?;
    let scheme = v
        .pointer("/schemes/0")
        .and_then(Value::as_str)
        .unwrap_or("https");
    let base = v.get("basePath").and_then(Value::as_str).unwrap_or("");
    Some(format!("{scheme}://{host}{base}"))
}

/// A YAML line with a key: its line, indent (of the key, after any
/// `- `), whether it begins a list item, the key and the value after it.
struct YLine {
    line: usize,
    indent: usize,
    item: bool,
    key: String,
    value: String,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s.split(" #").next().unwrap_or(s).trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn yaml_lines(text: &str) -> Vec<YLine> {
    let mut out = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let t = raw.trim_start();
        if t.is_empty() || t.starts_with('#') || t.starts_with("---") {
            continue;
        }
        let mut indent = raw.len() - t.len();
        let mut body = t;
        let item = t.starts_with("- ") || t == "-";
        if item {
            body = t[1..].trim_start();
            indent += t.len() - body.len();
        }
        // `key: value`, the key maybe quoted.
        let colon = if body.starts_with(['"', '\'']) {
            let q = &body[..1];
            body[1..]
                .find(q)
                .and_then(|e| body[e + 2..].starts_with(':').then_some(e + 2))
        } else {
            body.find(": ")
                .or_else(|| body.ends_with(':').then(|| body.len() - 1))
        };
        let Some(c) = colon else {
            if item {
                out.push(YLine {
                    line: n,
                    indent,
                    item,
                    key: String::new(),
                    value: unquote(body),
                });
            }
            continue;
        };
        out.push(YLine {
            line: n,
            indent,
            item,
            key: unquote(&body[..c]),
            value: unquote(&body[c + 1..]),
        });
    }
    out
}

/// The lines under `lines[i]` (more indented), as a range of indices.
fn children(lines: &[YLine], i: usize) -> std::ops::Range<usize> {
    let ind = lines[i].indent;
    let mut j = i + 1;
    while j < lines.len() && (lines[j].indent > ind || (lines[j].item && lines[j].indent > ind)) {
        j += 1;
    }
    i + 1..j
}

/// The direct children's indices (the first indent below `i`).
fn direct(lines: &[YLine], r: std::ops::Range<usize>) -> Vec<usize> {
    let Some(first) = r.clone().next() else {
        return Vec::new();
    };
    let ind = lines[first].indent;
    r.filter(|&k| lines[k].indent == ind).collect()
}

/// `parameters:` under `lines[i]`: the query ones' names.
fn yaml_query(lines: &[YLine], i: usize) -> Vec<String> {
    let mut out = Vec::new();
    for k in direct(lines, children(lines, i)) {
        if lines[k].key != "parameters" {
            continue;
        }
        // Each `- ` item: its `in` and `name`, at the item's indent.
        let r = children(lines, k);
        let items: Vec<usize> = r.clone().filter(|&j| lines[j].item).collect();
        for (n, &start) in items.iter().enumerate() {
            let end = items.get(n + 1).copied().unwrap_or(r.end);
            let ind = lines[start].indent;
            let field = |key: &str| {
                (start..end)
                    .find(|&j| lines[j].indent == ind && lines[j].key == key)
                    .map(|j| lines[j].value.clone())
            };
            if field("in").as_deref() == Some("query")
                && let Some(name) = field("name")
            {
                out.push(name);
            }
        }
    }
    out
}

fn read_yaml(text: &str) -> (Vec<Op>, Option<String>) {
    let lines = yaml_lines(text);
    let top: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].indent == 0).collect();
    let find_top = |k: &str| top.iter().copied().find(|&i| lines[i].key == k);
    let mut server = find_top("servers").and_then(|s| {
        children(&lines, s)
            .find(|&j| lines[j].key == "url")
            .map(|j| lines[j].value.clone())
    });
    if server.is_none()
        && let Some(h) = find_top("host")
    {
        let scheme = find_top("schemes")
            .and_then(|s| children(&lines, s).next().map(|j| lines[j].value.clone()))
            .unwrap_or_else(|| "https".into());
        let base = find_top("basePath").map_or(String::new(), |b| lines[b].value.clone());
        server = Some(format!("{scheme}://{}{base}", lines[h].value));
    }
    let Some(p) = find_top("paths") else {
        return (Vec::new(), server);
    };
    let mut ops = Vec::new();
    for pi in direct(&lines, children(&lines, p)) {
        let path = lines[pi].key.clone();
        if !path.starts_with('/') {
            continue;
        }
        let shared = yaml_query(&lines, pi);
        for mi in direct(&lines, children(&lines, pi)) {
            let m = lines[mi].key.to_ascii_lowercase();
            if !METHODS.contains(&m.as_str()) {
                continue;
            }
            let mut query = shared.clone();
            for q in yaml_query(&lines, mi) {
                if !query.contains(&q) {
                    query.push(q);
                }
            }
            ops.push(Op {
                method: m,
                path: path.clone(),
                query,
                line: lines[pi].line as u32,
            });
        }
    }
    (ops, server)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = "openapi: 3.0.0\ninfo:\n  title: Todos\nservers:\n  - url: https://api.example.org/v1\n    description: prod\npaths:\n  /todos:\n    parameters:\n      - name: tag\n        in: query\n    get:\n      summary: List\n      parameters:\n        - in: query\n          name: limit\n          schema:\n            type: integer\n        - name: X-Id\n          in: header\n    post:\n      summary: Make one\n  '/todos/{id}':\n    get: {}\n    delete:\n      responses: {}\ncomponents:\n  schemas: {}\n";

    #[test]
    fn yaml_specs() {
        let e = endpoints(Path::new("/p/openapi.yaml"), YAML);
        let got: Vec<(String, String, Vec<String>, u32)> = e
            .iter()
            .map(|e| (e.method.clone(), e.path.clone(), e.query.clone(), e.line))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "GET".into(),
                    "/v1/todos".into(),
                    vec!["tag".into(), "limit".into()],
                    7
                ),
                ("POST".into(), "/v1/todos".into(), vec!["tag".into()], 7),
                ("GET".into(), "/v1/todos/{id}".into(), vec![], 22),
                ("DELETE".into(), "/v1/todos/{id}".into(), vec![], 22),
            ]
        );
        assert_eq!(e[0].base_url.as_deref(), Some("https://api.example.org"));
        assert_eq!(e[0].framework, "OpenAPI");
    }

    #[test]
    fn json_and_swagger_specs() {
        let text = "{\n  \"swagger\": \"2.0\",\n  \"host\": \"localhost:8080\",\n  \"basePath\": \"/api\",\n  \"schemes\": [\"http\"],\n  \"paths\": {\n    \"/pets\": {\n      \"get\": {\"parameters\": [{\"name\": \"q\", \"in\": \"query\"}]}\n    }\n  }\n}\n";
        let e = endpoints(Path::new("/p/swagger.json"), text);
        assert_eq!(e.len(), 1);
        assert_eq!(
            (e[0].method.as_str(), e[0].path.as_str()),
            ("GET", "/api/pets")
        );
        assert_eq!(e[0].query, ["q"]);
        assert_eq!(e[0].line, 6);
        assert_eq!(e[0].base_url.as_deref(), Some("http://localhost:8080"));
    }

    #[test]
    fn spec_names() {
        for n in [
            "openapi.yaml",
            "swagger.json",
            "api.openapi.yml",
            "openapi-v2.json",
            "Swagger.YAML",
        ] {
            assert!(is_spec(n), "{n}");
        }
        for n in ["package.json", "openapi.txt", "api.yaml"] {
            assert!(!is_spec(n), "{n}");
        }
    }

    #[test]
    fn found_in_a_project() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-openapi-{stamp}"));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/x")).unwrap();
        std::fs::write(dir.join("docs/openapi.yaml"), YAML).unwrap();
        std::fs::write(dir.join("node_modules/x/openapi.yaml"), YAML).unwrap();
        assert_eq!(find(&dir).len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
