//! External Documentation (⇧F1, S25, IntelliJ's): the web page about the
//! name at the caret, found from where it's declared (the server's
//! `textDocument/definition`):
//!
//! - **JavaScript's built-ins and the DOM** (TypeScript's `lib.*.d.ts`):
//!   MDN's page (`Global_Objects/Array/map`, `API/Element/addEventListener`).
//! - **A package's** (in `node_modules`, or its `@types`): the package's
//!   homepage (its `package.json`'s), else its npm page.

use std::path::{Path, PathBuf};

use oxide_workbench::language::{ServerAnswer, ServerRequest, position_params};
use serde_json::Value;

pub fn request(extensions: Vec<&'static str>) -> ServerRequest {
    ServerRequest {
        extensions,
        action: oxide_ui::kit::Action::new("editor.externalDocumentation"),
        title: "External Documentation",
        keys: Some("shift+f1"),
        method: "textDocument/definition",
        params: position_params,
        answer,
    }
}

/// The first place the answer names: its file and its name's line and
/// column (0-based, UTF-16 as the server counts; ASCII in declarations).
fn place(v: &Value) -> Option<(PathBuf, usize, usize)> {
    let first = match v {
        Value::Array(a) => a.first()?,
        v if v.is_object() => v,
        _ => return None,
    };
    let (uri, range) = match first.get("targetUri") {
        Some(u) => (u, &first["targetSelectionRange"]),
        None => (&first["uri"], &first["range"]),
    };
    let path = oxide_lsp::uri_to_path(uri.as_str()?)?;
    let line = range["start"]["line"].as_u64()? as usize;
    let col = range["start"]["character"].as_u64()? as usize;
    Some((path, line, col))
}

fn answer(v: &Value) -> ServerAnswer {
    let Some((path, line, col)) = place(v) else {
        return ServerAnswer::Nothing("No declaration found".into());
    };
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    match page_for(&path, &text, line, col) {
        Some(url) => ServerAnswer::Open(url),
        None => ServerAnswer::Nothing("No external documentation for this".into()),
    }
}

/// The page for the declaration at `line`, `col` of `path` (its `text`).
pub fn page_for(path: &Path, text: &str, line: usize, col: usize) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with("lib.") && name.ends_with(".d.ts") {
        return mdn_page(name, text, line, col);
    }
    package_page(path)
}

/// The identifier at `col` of `line`.
fn word_at(text: &str, line: usize, col: usize) -> Option<String> {
    let l = text.lines().nth(line)?;
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let start = l.get(..col)?.rfind(|c| !ident(c)).map_or(0, |i| i + 1);
    let end = l[col..].find(|c| !ident(c)).map_or(l.len(), |i| col + i);
    let w = &l[start..end];
    (!w.is_empty()).then(|| w.to_string())
}

/// The interface (or `declare var`'s type, or namespace) whose block holds
/// `line`: an unindented declaration above it, before its closing `}`.
fn container(text: &str, line: usize) -> Option<String> {
    let lines: Vec<&str> = text.lines().take(line).collect();
    for l in lines.iter().rev() {
        if l.starts_with('}') {
            return None;
        }
        for kw in [
            "interface ",
            "declare namespace ",
            "declare var ",
            "declare class ",
        ] {
            if let Some(rest) = l.strip_prefix(kw) {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                return (!name.is_empty()).then_some(name);
            }
        }
    }
    None
}

/// MDN's page for a name TypeScript's libraries declare.
fn mdn_page(lib: &str, text: &str, line: usize, col: usize) -> Option<String> {
    let word = word_at(text, line, col)?;
    let dom = lib.contains("dom") || lib.contains("webworker");
    let owner = container(text, line)
        // `interface ArrayConstructor` and friends are the global's.
        .map(|c| {
            c.strip_suffix("Constructor")
                .map(str::to_string)
                .unwrap_or(c)
        })
        .filter(|c| *c != word);
    let base = if dom {
        "https://developer.mozilla.org/docs/Web/API"
    } else {
        "https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects"
    };
    Some(match owner {
        Some(o) => format!("{base}/{o}/{word}"),
        None => format!("{base}/{word}"),
    })
}

/// A package's page: the `package.json` nearest above the file inside
/// `node_modules` (its `homepage`), else npm's page for it (`@types/x` is
/// `x`'s).
fn package_page(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let nm = parts.iter().rposition(|p| p == "node_modules")?;
    let first = parts.get(nm + 1)?;
    let (name, len) = if first.starts_with('@') {
        (format!("{first}/{}", parts.get(nm + 2)?), 2)
    } else {
        (first.clone(), 1)
    };
    let dir: PathBuf = parts[..=nm + len].iter().collect();
    let homepage = std::fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["homepage"].as_str().map(str::to_string))
        .filter(|h| h.starts_with("https://") || h.starts_with("http://"));
    let npm_name = name
        .strip_prefix("@types/")
        .map(|n| {
            // `@types/scope__name` is `@scope/name`'s.
            match n.split_once("__") {
                Some((s, n)) => format!("@{s}/{n}"),
                None => n.to_string(),
            }
        })
        .unwrap_or(name.clone());
    Some(homepage.unwrap_or_else(|| format!("https://www.npmjs.com/package/{npm_name}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages() {
        let es = "interface Array<T> {\n    map<U>(f: (v: T) => U): U[];\n}\ninterface ArrayConstructor {\n    isArray(a: any): a is any[];\n}\ndeclare var Array: ArrayConstructor;\n";
        let lib = Path::new("/n/typescript/lib/lib.es5.d.ts");
        assert_eq!(
            page_for(lib, es, 1, 4).as_deref(),
            Some(
                "https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/Array/map"
            )
        );
        assert_eq!(
            page_for(lib, es, 4, 6).as_deref(),
            Some(
                "https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/Array/isArray"
            )
        );
        assert_eq!(
            page_for(lib, es, 6, 12).as_deref(),
            Some(
                "https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/Array"
            )
        );
        let dom =
            "interface Element extends Node {\n    addEventListener(type: string): void;\n}\n";
        assert_eq!(
            page_for(Path::new("/n/lib.dom.d.ts"), dom, 1, 6).as_deref(),
            Some("https://developer.mozilla.org/docs/Web/API/Element/addEventListener")
        );
        // A package: its homepage, else npm's page.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("oxide-ts-docs-{stamp}"));
        let pkg = root.join("node_modules/left-pad");
        std::fs::create_dir_all(pkg.join("lib")).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"homepage":"https://left.pad/"}"#,
        )
        .unwrap();
        assert_eq!(
            page_for(&pkg.join("lib/index.d.ts"), "", 0, 0).as_deref(),
            Some("https://left.pad/")
        );
        let types = root.join("node_modules/@types/scope__thing/index.d.ts");
        assert_eq!(
            page_for(&types, "", 0, 0).as_deref(),
            Some("https://www.npmjs.com/package/@scope/thing")
        );
        assert_eq!(page_for(&root.join("src/app.ts"), "", 0, 0), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
