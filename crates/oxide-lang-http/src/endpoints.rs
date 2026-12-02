//! Request files and the project's web endpoints (D-914), as IntelliJ's
//! HTTP Client has them with a framework's endpoints:
//!
//! - **Completion** of a request's URL: the endpoints' paths (with the
//!   address the app listens on when the URL has none yet), and after `?`
//!   the handler's query parameters.
//! - **Go to Declaration** from a request's URL to its handler.
//! - **Endpoint actions** (the Endpoints window's menu): Generate Request
//!   in HTTP Client (into the `generated-requests.http` scratch), and Find
//!   Usages in the project's request files.

use std::path::{Path, PathBuf};

use oxide_workbench::language::{Endpoint, EndpointAction, EndpointOutcome, endpoint_matches};

/// A request line's method and URL, if `line` is one.
pub fn request_line(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    let (method, rest) = t.split_once(' ')?;
    if !method.chars().all(|c| c.is_ascii_uppercase()) || method.is_empty() {
        return None;
    }
    let url = rest.trim().split(' ').next()?;
    Some((method, url))
}

/// A URL's path (`{{host}}/todos/1?x` → `/todos/1?x`): the scheme and
/// host, or a leading `{{variable}}`, taken off.
pub fn url_path(url: &str) -> &str {
    if let Some(rest) = url.strip_prefix("{{") {
        return rest.find("}}").map_or("", |i| &rest[i + 2..]);
    }
    if let Some(i) = url.find("://") {
        let after = &url[i + 3..];
        return after.find('/').map_or("", |j| &after[j..]);
    }
    url
}

/// The endpoints a request goes to: its method's first (any method's
/// when none has it).
fn matching<'a>(all: &'a [Endpoint], method: &str, path: &str) -> Vec<&'a Endpoint> {
    let hits: Vec<&Endpoint> = all
        .iter()
        .filter(|e| endpoint_matches(&e.path, path))
        .collect();
    let same: Vec<&Endpoint> = hits
        .iter()
        .copied()
        .filter(|e| e.method == method || e.method == "*")
        .collect();
    if same.is_empty() { hits } else { same }
}

/// Completions for the URL being typed (`typed`: from the URL's start to
/// the caret): (label, what replaces `typed`, detail).
pub fn url_completions(
    all: &[Endpoint],
    method: &str,
    typed: &str,
) -> Vec<(String, String, String)> {
    if let Some((before_q, q)) = typed.split_once('?') {
        // Query parameters: the handler's, not yet in the URL.
        let path = url_path(before_q);
        let mut out = Vec::new();
        let done: Vec<&str> = q.split('&').filter_map(|kv| kv.split('=').next()).collect();
        let last_start = typed.len() - q.rsplit('&').next().unwrap_or("").len();
        for e in matching(all, method, path) {
            for p in &e.query {
                if done[..done.len().saturating_sub(1)].contains(&p.as_str())
                    || out
                        .iter()
                        .any(|(l, _, _): &(String, String, String)| l == p)
                {
                    continue;
                }
                out.push((
                    p.clone(),
                    format!("{}{p}=", &typed[..last_start]),
                    format!(
                        "Query parameter of {}",
                        e.handler.as_deref().unwrap_or(&e.path)
                    ),
                ));
            }
        }
        return out;
    }
    // The part the URL keeps: its host, `{{variable}}` or nothing (the
    // app's address is added then).
    let path = url_path(typed);
    let prefix = &typed[..typed.len() - path.len()];
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut seen = Vec::new();
    for e in all {
        if seen.contains(&&e.path) {
            continue;
        }
        seen.push(&e.path);
        let methods: Vec<&str> = all
            .iter()
            .filter(|x| x.path == e.path)
            .map(|x| x.method.as_str())
            .collect();
        let base = if prefix.is_empty() {
            e.base_url.clone().unwrap_or_default()
        } else {
            prefix.to_string()
        };
        let label = format!("{base}{}", e.path);
        out.push((
            e.path.clone(),
            label,
            format!("{} ({})", methods.join(", "), e.framework),
        ));
    }
    // This method's first.
    out.sort_by_key(|(p, ..)| {
        !all.iter()
            .any(|e| &e.path == p && (e.method == method || e.method == "*"))
    });
    out
}

/// The handler a request line's URL goes to.
pub fn handler_for(all: &[Endpoint], method: &str, url: &str) -> Option<(PathBuf, u32)> {
    let path = url_path(url);
    if path.is_empty() || path.contains("{{") && !path.starts_with('/') {
        return None;
    }
    matching(all, method, path)
        .first()
        .map(|e| (e.file.clone(), e.line))
}

/// A request for the endpoint, as Generate Request writes it.
pub fn request_text(e: &Endpoint) -> String {
    let method = if e.method == "*" { "GET" } else { &e.method };
    let base = e
        .base_url
        .clone()
        .unwrap_or_else(|| "http://localhost:8080".into());
    let query = if e.query.is_empty() {
        String::new()
    } else {
        let q: Vec<String> = e.query.iter().map(|p| format!("{p}=")).collect();
        format!("?{}", q.join("&"))
    };
    let mut s = format!("###\n{method} {base}{}{query}\n", e.path);
    if matches!(method, "POST" | "PUT" | "PATCH") {
        s.push_str("Content-Type: application/json\n\n{}\n");
    }
    s
}

/// Generate Request in HTTP Client: the request added to the end of the
/// `generated-requests.http` scratch, opened at it.
fn generate(e: &Endpoint, _root: &Path) -> EndpointOutcome {
    let Some(dir) = oxide_workbench::state::scratches_dir() else {
        return EndpointOutcome::Notice("No folder for scratch files".into());
    };
    let file = dir.join("generated-requests.http");
    let mut text = std::fs::read_to_string(&file).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if !text.is_empty() {
        text.push('\n');
    }
    // The request line (after `###`).
    let line = text.matches('\n').count() as u32 + 1;
    text.push_str(&request_text(e));
    match std::fs::write(&file, text) {
        Ok(()) => EndpointOutcome::Open(file, line),
        Err(err) => EndpointOutcome::Notice(format!("Couldn't write {}: {err}", file.display())),
    }
}

/// The project's request files.
fn http_files(root: &Path) -> Vec<PathBuf> {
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
            } else if crate::EXTENSIONS
                .iter()
                .any(|x| name.ends_with(&format!(".{x}")))
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// The requests to the endpoint in `files`' texts.
pub fn usages(e: &Endpoint, files: &[(PathBuf, String)]) -> Vec<(PathBuf, u32, String)> {
    let mut out = Vec::new();
    for (f, text) in files {
        for (i, l) in text.lines().enumerate() {
            if let Some((method, url)) = request_line(l)
                && (e.method == "*" || e.method == method)
                && endpoint_matches(&e.path, url_path(url))
            {
                out.push((f.clone(), i as u32, l.trim().to_string()));
            }
        }
    }
    out
}

/// Find Usages in Requests: the project's request files' requests to it.
fn find_usages(e: &Endpoint, root: &Path) -> EndpointOutcome {
    let files: Vec<(PathBuf, String)> = http_files(root)
        .into_iter()
        .filter_map(|p| Some((p.clone(), std::fs::read_to_string(&p).ok()?)))
        .collect();
    let found = usages(e, &files);
    if found.is_empty() {
        EndpointOutcome::Notice(format!(
            "No requests to {} {} in the project's request files",
            e.method, e.path
        ))
    } else {
        EndpointOutcome::Places(found)
    }
}

pub fn actions() -> Vec<EndpointAction> {
    vec![
        EndpointAction {
            title: "Generate Request in HTTP Client",
            run: generate,
        },
        EndpointAction {
            title: "Find Usages in Requests",
            run: find_usages,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(method: &str, path: &str, query: &[&str]) -> Endpoint {
        Endpoint {
            framework: "axum".into(),
            method: method.into(),
            path: path.into(),
            handler: Some("h".into()),
            file: PathBuf::from("/p/src/a.rs"),
            line: 7,
            query: query.iter().map(|s| s.to_string()).collect(),
            base_url: Some("http://localhost:3000".into()),
            route: None,
        }
    }

    #[test]
    fn completes_and_navigates_urls() {
        let all = [
            ep("GET", "/todos", &["done", "tag"]),
            ep("POST", "/todos", &[]),
            ep("DELETE", "/todos/{id}", &[]),
        ];
        assert_eq!(
            request_line("GET {{host}}/todos HTTP/1.1"),
            Some(("GET", "{{host}}/todos"))
        );
        assert_eq!(url_path("http://a:1/x?y"), "/x?y");
        assert_eq!(url_path("{{host}}/x"), "/x");
        // No host yet: the app's address.
        let c = url_completions(&all, "DELETE", "/to");
        assert_eq!(c[0].1, "http://localhost:3000/todos/{id}");
        assert_eq!(c[1].2, "GET, POST (axum)");
        // A variable host stays.
        let c = url_completions(&all, "GET", "{{host}}/");
        assert_eq!(c[0].1, "{{host}}/todos");
        // Query parameters, those not given yet.
        let q = url_completions(&all, "GET", "{{host}}/todos?done=1&t");
        assert_eq!(
            q,
            [(
                "tag".to_string(),
                "{{host}}/todos?done=1&tag=".to_string(),
                "Query parameter of h".to_string()
            )]
        );
        assert_eq!(
            handler_for(&all, "DELETE", "http://localhost:3000/todos/42"),
            Some((PathBuf::from("/p/src/a.rs"), 7))
        );
        assert_eq!(handler_for(&all, "GET", "/nothing"), None);
        let files = vec![(
            PathBuf::from("/p/a.http"),
            "GET {{host}}/todos?done=true\n\n###\nDELETE {{host}}/todos/1\n".to_string(),
        )];
        assert_eq!(usages(&all[0], &files).len(), 1);
        assert_eq!(usages(&all[2], &files)[0].1, 3);
        assert_eq!(
            request_text(&all[0]),
            "###\nGET http://localhost:3000/todos?done=&tag=\n"
        );
    }
}
