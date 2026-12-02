//! Axum's endpoints (D-914), as RustRover finds them: the project's
//! `Router` building read with tree-sitter.
//!
//! - **Routes:** `.route("/path", get(h).post(h2))` (and `routing::get`,
//!   `any`, `on(MethodFilter::GET, h)`), each method an endpoint.
//! - **Prefixes:** `.nest("/todos", todos::router())` puts another
//!   function's routes under it; `.merge(other())` as they are. The
//!   functions are found by name, the module path's last part naming the
//!   file (`todos::router` in `todos.rs` or `todos/mod.rs`).
//! - **Handlers:** each method's handler function, where it's declared,
//!   and its query's parameters (`Query<T>`: `T`'s fields).
//! - **The address:** `SocketAddr::from(([127, 0, 0, 1], 3000))` or a
//!   `"0.0.0.0:3000"` the code binds, as `http://localhost:3000`.
//!
//! Also the gutter's endpoint marks on handlers, and the inlay hint after
//! a nested route's path with its whole path.

use std::path::{Path, PathBuf};

use oxide_syntax::tree_sitter::{Node, Parser, Tree};
use oxide_workbench::language::{
    Endpoint, EndpointsContribution, GutterLink, GutterLinkIcon, GutterLinksContribution,
    GutterTarget, InlaysContribution,
};

const METHODS: &[&str] = &[
    "get", "post", "put", "patch", "delete", "head", "options", "trace", "any",
];

fn src<'a>(n: Node, text: &'a str) -> &'a str {
    &text[n.byte_range()]
}

fn parse(text: &str) -> Option<Tree> {
    let mut p = Parser::new();
    p.set_language(&crate::LANGUAGE.into()).ok()?;
    p.parse(text, None)
}

/// The project's Rust files (its `target` and hidden folders left out),
/// at most a few thousand.
fn rust_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if name.ends_with(".rs") {
                out.push(p);
                if out.len() > 5000 {
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}

/// A string literal's text (`"/todos"` → `/todos`).
fn string_value(n: Node, text: &str) -> Option<String> {
    if n.kind() != "string_literal" {
        return None;
    }
    let s = src(n, text);
    Some(s.trim_start_matches('"').trim_end_matches('"').to_string())
}

/// A call's callee's last name and the module before it (`todos::router`
/// → (`router`, `todos`)).
fn callee(n: Node, text: &str) -> Option<(String, Option<String>)> {
    let f = n.child_by_field_name("function")?;
    match f.kind() {
        "identifier" => Some((src(f, text).to_string(), None)),
        "scoped_identifier" => {
            let name = src(f.child_by_field_name("name")?, text).to_string();
            let module = f
                .child_by_field_name("path")
                .map(|p| src(p, text).rsplit("::").next().unwrap_or("").to_string());
            Some((name, module))
        }
        _ => None,
    }
}

/// A method chain's calls on a receiver: `.route(..)`, `.nest(..)`…
fn method_calls<'t>(n: Node<'t>, text: &str, out: &mut Vec<(String, Node<'t>)>) {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if x.kind() == "call_expression"
            && let Some(f) = x.child_by_field_name("function")
            && f.kind() == "field_expression"
            && let Some(field) = f.child_by_field_name("field")
        {
            out.push((src(field, text).to_string(), x));
        }
        let mut c = x.walk();
        stack.extend(x.named_children(&mut c));
    }
}

/// A call's arguments.
fn args<'t>(call: Node<'t>) -> Vec<Node<'t>> {
    call.child_by_field_name("arguments")
        .map(|a| {
            let mut c = a.walk();
            a.named_children(&mut c)
                .filter(|x| x.kind() != "line_comment" && x.kind() != "block_comment")
                .collect()
        })
        .unwrap_or_default()
}

/// A handler expression's name (`list`, `handlers::list` → `list`); a
/// closure has none.
fn handler_name(n: Node, text: &str) -> Option<(String, Option<String>)> {
    match n.kind() {
        "identifier" => Some((src(n, text).to_string(), None)),
        "scoped_identifier" => {
            let name = src(n.child_by_field_name("name")?, text).to_string();
            let module = n
                .child_by_field_name("path")
                .map(|p| src(p, text).rsplit("::").next().unwrap_or("").to_string());
            Some((name, module))
        }
        _ => None,
    }
}

/// A method router (`get(a).post(b)`, `routing::get(a)`,
/// `on(MethodFilter::GET, a)`): each method and its handler.
fn methods(n: Node, text: &str) -> Vec<(String, Option<Named>)> {
    let mut out = Vec::new();
    let mut x = Some(n);
    while let Some(call) = x.filter(|c| c.kind() == "call_expression") {
        let f = call.child_by_field_name("function");
        let (name, next) = match f.map(|f| f.kind()) {
            Some("field_expression") => {
                let f = f.unwrap();
                (
                    f.child_by_field_name("field")
                        .map(|x| src(x, text).to_string()),
                    f.child_by_field_name("value"),
                )
            }
            Some("identifier") => (f.map(|f| src(f, text).to_string()), None),
            Some("scoped_identifier") => (
                f.and_then(|f| f.child_by_field_name("name"))
                    .map(|x| src(x, text).to_string()),
                None,
            ),
            _ => (None, None),
        };
        let a = args(call);
        match name.as_deref() {
            Some(m) if METHODS.contains(&m) => {
                let h = a.first().and_then(|h| handler_name(*h, text));
                let method = if m == "any" {
                    "*".to_string()
                } else {
                    m.to_uppercase()
                };
                out.push((method, h));
            }
            Some("on") if a.len() == 2 => {
                let m = src(a[0], text)
                    .rsplit("::")
                    .next()
                    .unwrap_or("")
                    .to_uppercase();
                out.push((m, handler_name(a[1], text)));
            }
            _ => {}
        }
        x = next;
    }
    out.reverse();
    out
}

/// A name and the module before it (`todos::router`).
type Named = (String, Option<String>);

/// A function that builds routes: its name, file, and what it adds.
struct RouterFn {
    name: String,
    file: PathBuf,
    module: String,
    items: Vec<Item>,
}

enum Item {
    Route {
        path: String,
        end: usize,
        /// The route's line (0-based): a closure's place.
        line: u32,
        methods: Vec<(String, Option<Named>)>,
    },
    Nest {
        prefix: String,
        target: (String, Option<String>),
    },
    Merge((String, Option<String>)),
}

/// A file's module name: `todos` for `todos.rs` or `todos/mod.rs`.
fn module_of(p: &Path) -> String {
    match p.file_stem().and_then(|s| s.to_str()) {
        Some("mod") | Some("lib") | Some("main") => p
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        Some(s) => s.to_string(),
        None => String::new(),
    }
}

/// Everything read from the files.
#[derive(Default)]
struct Project {
    routers: Vec<RouterFn>,
    /// Functions: name, module, file, line.
    fns: Vec<(String, String, PathBuf, u32)>,
    /// Structs: name, fields.
    structs: Vec<(String, Vec<String>)>,
    /// Handlers' query types: (fn name, module) → type name.
    queries: Vec<(String, String, String)>,
    base_url: Option<String>,
}

fn read_file(p: &Path, text: &str, project: &mut Project) {
    let Some(tree) = parse(text) else { return };
    let module = module_of(p);
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "function_item" => {
                let Some(name) = n
                    .child_by_field_name("name")
                    .map(|x| src(x, text).to_string())
                else {
                    continue;
                };
                project.fns.push((
                    name.clone(),
                    module.clone(),
                    p.to_path_buf(),
                    n.start_position().row as u32,
                ));
                // `Query(q): Query<T>`.
                if let Some(params) = n.child_by_field_name("parameters") {
                    let ps = src(params, text);
                    if let Some(i) = ps.find("Query<") {
                        let t: String = ps[i + 6..]
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
                            .collect();
                        let t = t.rsplit("::").next().unwrap_or("").to_string();
                        project.queries.push((name.clone(), module.clone(), t));
                    }
                }
                if let Some(body) = n.child_by_field_name("body") {
                    let mut calls = Vec::new();
                    method_calls(body, text, &mut calls);
                    let mut items = Vec::new();
                    for (m, call) in calls {
                        let a = args(call);
                        match (m.as_str(), a.as_slice()) {
                            ("route", [path, router]) => {
                                if let Some(path_s) = string_value(*path, text) {
                                    items.push(Item::Route {
                                        path: path_s,
                                        end: path.end_byte(),
                                        line: path.start_position().row as u32,
                                        methods: methods(*router, text),
                                    });
                                }
                            }
                            ("nest", [prefix, target]) => {
                                if let (Some(prefix), Some(t)) = (
                                    string_value(*prefix, text),
                                    (target.kind() == "call_expression")
                                        .then(|| callee(*target, text))
                                        .flatten(),
                                ) {
                                    items.push(Item::Nest { prefix, target: t });
                                }
                            }
                            ("merge", [target]) if target.kind() == "call_expression" => {
                                if let Some(t) = callee(*target, text) {
                                    items.push(Item::Merge(t));
                                }
                            }
                            _ => {}
                        }
                    }
                    // Calls were found innermost-last: in writing order.
                    items.sort_by_key(|i| match i {
                        Item::Route { end, .. } => *end,
                        _ => 0,
                    });
                    if !items.is_empty() {
                        project.routers.push(RouterFn {
                            name: name.clone(),
                            file: p.to_path_buf(),
                            module: module.clone(),
                            items,
                        });
                    }
                }
            }
            "struct_item" => {
                if let Some(name) = n.child_by_field_name("name") {
                    let mut fields = Vec::new();
                    if let Some(body) = n.child_by_field_name("body") {
                        let mut c = body.walk();
                        for f in body.named_children(&mut c) {
                            if f.kind() == "field_declaration"
                                && let Some(fname) = f.child_by_field_name("name")
                            {
                                fields.push(src(fname, text).to_string());
                            }
                        }
                    }
                    project.structs.push((src(name, text).to_string(), fields));
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        stack.extend(n.named_children(&mut c));
    }
    // The address: `([a, b, c, d], port)` or "host:port".
    if project.base_url.is_none() && (text.contains("bind") || text.contains("SocketAddr")) {
        let port = text
            .find("SocketAddr::from((")
            .and_then(|i| {
                let rest = &text[i..];
                let close = rest.find("],")?;
                let digits: String = rest[close + 2..]
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse::<u16>().ok()
            })
            .or_else(|| {
                text.split('"').skip(1).step_by(2).find_map(|s| {
                    let (host, port) = s.rsplit_once(':')?;
                    (host.chars().all(|c| c.is_ascii_digit() || c == '.') || host == "localhost")
                        .then(|| port.parse::<u16>().ok())
                        .flatten()
                })
            });
        if let Some(port) = port {
            project.base_url = Some(format!("http://localhost:{port}"));
        }
    }
}

fn join(prefix: &str, path: &str) -> String {
    let p = prefix.trim_end_matches('/');
    let path = path.trim_start_matches('/');
    match (p.is_empty(), path.is_empty()) {
        (true, true) => "/".into(),
        (_, true) => p.to_string(),
        _ => format!("{p}/{path}"),
    }
}

impl Project {
    fn router(&self, name: &str, module: Option<&str>, from: &Path) -> Option<usize> {
        let fits = |r: &&RouterFn| r.name == name;
        let all: Vec<usize> = (0..self.routers.len())
            .filter(|&i| fits(&&self.routers[i]))
            .collect();
        all.iter()
            .copied()
            .find(|&i| module.is_some_and(|m| self.routers[i].module == m))
            .or_else(|| all.iter().copied().find(|&i| self.routers[i].file == from))
            .or_else(|| all.first().copied())
    }

    fn handler(
        &self,
        name: &str,
        module: Option<&str>,
        from: &Path,
    ) -> Option<(PathBuf, u32, String)> {
        let found: Vec<&(String, String, PathBuf, u32)> =
            self.fns.iter().filter(|(n, ..)| n == name).collect();
        let f = found
            .iter()
            .find(|(_, m, ..)| module.is_some_and(|x| m == x))
            .or_else(|| found.iter().find(|(_, _, p, _)| p == from))
            .or_else(|| found.first())?;
        Some((f.2.clone(), f.3, f.1.clone()))
    }

    fn query(&self, handler: &str, module: &str) -> Vec<String> {
        self.queries
            .iter()
            .find(|(h, m, _)| h == handler && m == module)
            .and_then(|(_, _, t)| self.structs.iter().find(|(n, _)| n == t))
            .map(|(_, f)| f.clone())
            .unwrap_or_default()
    }

    fn walk(&self, i: usize, prefix: &str, seen: &mut Vec<usize>, out: &mut Vec<Endpoint>) {
        if seen.contains(&i) {
            return;
        }
        seen.push(i);
        let r = &self.routers[i];
        for item in &r.items {
            match item {
                Item::Route {
                    path,
                    end,
                    line: route_line,
                    methods,
                } => {
                    let whole = join(prefix, path);
                    for (method, h) in methods {
                        let found = h
                            .as_ref()
                            .and_then(|(n, m)| self.handler(n, m.as_deref(), &r.file));
                        let (file, line, query) = match (&found, h) {
                            (Some((f, l, m)), Some((n, _))) => (f.clone(), *l, self.query(n, m)),
                            _ => (r.file.clone(), *route_line, Vec::new()),
                        };
                        out.push(Endpoint {
                            framework: "axum".into(),
                            method: method.clone(),
                            path: whole.clone(),
                            handler: h.as_ref().map(|(n, _)| n.clone()),
                            file,
                            line,
                            query,
                            base_url: self.base_url.clone(),
                            route: Some((r.file.clone(), *end)),
                        });
                    }
                }
                Item::Nest { prefix: p, target } => {
                    if let Some(t) = self.router(&target.0, target.1.as_deref(), &r.file) {
                        self.walk(t, &join(prefix, p), seen, out);
                    }
                }
                Item::Merge(target) => {
                    if let Some(t) = self.router(&target.0, target.1.as_deref(), &r.file) {
                        self.walk(t, prefix, seen, out);
                    }
                }
            }
        }
        seen.pop();
    }
}

/// The endpoints in the files given (path, text).
pub fn find_in(files: &[(PathBuf, String)]) -> Vec<Endpoint> {
    let mut project = Project::default();
    for (p, t) in files {
        if t.contains("fn ") || t.contains("struct ") {
            read_file(p, t, &mut project);
        }
    }
    // Roots: routers nobody nests or merges.
    let mut used = vec![false; project.routers.len()];
    for r in &project.routers {
        for item in &r.items {
            let t = match item {
                Item::Nest { target, .. } | Item::Merge(target) => target,
                Item::Route { .. } => continue,
            };
            if let Some(i) = project.router(&t.0, t.1.as_deref(), &r.file) {
                used[i] = true;
            }
        }
    }
    let mut out = Vec::new();
    for (i, used) in used.into_iter().enumerate() {
        if !used {
            project.walk(i, "", &mut Vec::new(), &mut out);
        }
    }
    out
}

/// The project's endpoints: only where it uses Axum.
pub fn find(root: &Path) -> Vec<Endpoint> {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    let files: Vec<(PathBuf, String)> = rust_files(root)
        .into_iter()
        .filter_map(|p| Some((p.clone(), std::fs::read_to_string(&p).ok()?)))
        .collect();
    let uses_axum = manifest.contains("axum")
        || files
            .iter()
            .any(|(_, t)| t.contains("use axum") || t.contains("axum::"));
    if !uses_axum {
        return Vec::new();
    }
    find_in(&files)
}

/// The gutter's endpoint marks: on each handler's line.
fn links(path: &Path, _text: &str, _root: &Path) -> Vec<GutterLink> {
    oxide_workbench::language::endpoints()
        .into_iter()
        .filter(|e| e.file == path && e.handler.is_some())
        .map(|e| GutterLink {
            line: e.line as usize,
            icon: GutterLinkIcon::Endpoint,
            tip: format!("{} {}: show in Endpoints", e.method, e.path),
            target: GutterTarget::Endpoint {
                method: e.method,
                path: e.path,
            },
        })
        .collect()
}

/// The inlay after a nested route's path: its whole path.
fn inlays(path: &Path, text: &str, _root: &Path) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for e in oxide_workbench::language::endpoints() {
        let Some((file, end)) = &e.route else {
            continue;
        };
        if file != path || *end > text.len() || out.iter().any(|(b, _)| b == end) {
            continue;
        }
        // Only where the route's own string isn't the whole path.
        let start = text[..*end].rfind('"').unwrap_or(*end);
        let written = text[..start]
            .rfind('"')
            .map(|s| &text[s + 1..start])
            .unwrap_or("");
        if written != e.path {
            out.push((*end, e.path.clone()));
        }
    }
    out
}

pub fn endpoints() -> EndpointsContribution {
    EndpointsContribution {
        extensions: vec!["rs"],
        find,
    }
}

pub fn gutter_links() -> GutterLinksContribution {
    GutterLinksContribution {
        extensions: vec!["rs"],
        find: links,
    }
}

pub fn inlay_hints() -> InlaysContribution {
    InlaysContribution {
        extensions: vec!["rs"],
        find: inlays,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nested_routes_handlers_and_queries() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/axum-service");
        let found = find(&fixture);
        let mut got: Vec<(String, String, Option<String>)> = found
            .iter()
            .map(|e| (e.method.clone(), e.path.clone(), e.handler.clone()))
            .collect();
        got.sort();
        let s = |m: &str, p: &str, h: Option<&str>| {
            (m.to_string(), p.to_string(), h.map(str::to_string))
        };
        assert_eq!(
            got,
            [
                s("DELETE", "/todos/{id}", Some("remove")),
                s("GET", "/health", None),
                s("GET", "/todos", Some("list")),
                s("GET", "/todos/{id}", Some("fetch")),
                s("PATCH", "/todos/{id}", Some("update")),
                s("POST", "/todos", Some("create")),
            ]
        );
        let list = found
            .iter()
            .find(|e| e.handler.as_deref() == Some("list"))
            .unwrap();
        assert!(list.file.ends_with("src/routes/todos.rs"));
        assert!(!list.query.is_empty(), "ListQuery's fields");
        assert_eq!(list.base_url.as_deref(), Some("http://localhost:3000"));
    }

    #[test]
    fn merges_and_paths_join() {
        let files = vec![(
            PathBuf::from("/p/src/main.rs"),
            "fn app() -> Router { Router::new().merge(api()).route(\"/\", any(root)) }\n\
             fn api() -> Router { Router::new().route(\"/x\", routing::get(x).on(MethodFilter::PUT, y)) }\n\
             async fn root() {}\nasync fn x() {}\nasync fn y() {}\n"
                .to_string(),
        )];
        let mut got: Vec<(String, String)> = find_in(&files)
            .into_iter()
            .map(|e| (e.method, e.path))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("*".to_string(), "/".to_string()),
                ("GET".to_string(), "/x".to_string()),
                ("PUT".to_string(), "/x".to_string())
            ]
        );
        assert_eq!(join("/a/", "/"), "/a");
        assert_eq!(join("", "/"), "/");
    }
}
