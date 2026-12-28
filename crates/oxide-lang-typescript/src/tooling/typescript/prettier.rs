//! Prettier (D-911), as IntelliJ's "Automatic Prettier configuration":
//! where the project has `prettier` installed and configured, it formats
//! the files (Reformat Code, and on save when that's on). Prettier has no
//! language server, so this is one, OxIDE's own, run in process (D-671):
//! formatting a document runs the project's
//! `node_modules/.bin/prettier --stdin-filepath <file>` on its text.

use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use oxide_lsp::{read_message, uri_to_path, write_message};
use serde_json::{Value, json};

/// The command that starts it (in process).
pub const COMMAND: &str = "oxide-prettier";

/// The project's Prettier: `node_modules/.bin/prettier` in the folder or
/// one of the three above it.
pub fn local_prettier(root: &Path) -> Option<PathBuf> {
    root.ancestors()
        .take(4)
        .map(|d| d.join("node_modules/.bin/prettier"))
        .find(|p| p.is_file())
}

const CONFIGS: &[&str] = &[
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.json5",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    ".prettierrc.toml",
    ".prettierrc.js",
    ".prettierrc.cjs",
    ".prettierrc.mjs",
    ".prettierrc.ts",
    ".prettierrc.cts",
    ".prettierrc.mts",
    "prettier.config.js",
    "prettier.config.cjs",
    "prettier.config.mjs",
    "prettier.config.ts",
    "prettier.config.cts",
    "prettier.config.mts",
];

/// Installed and configured (a config file, or `prettier` in
/// package.json), as IntelliJ's automatic configuration asks.
pub fn wanted(root: &Path) -> bool {
    let configured = CONFIGS.iter().any(|f| root.join(f).is_file())
        || std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|v| v.get("prettier").is_some());
    configured && local_prettier(root).is_some()
}

/// `text` (of `path`) as the project's Prettier formats it, or why not.
pub fn format(root: &Path, path: &Path, text: &str) -> Result<String, String> {
    let prettier = local_prettier(root).ok_or("Prettier isn't installed in the project")?;
    let mut child = std::process::Command::new(prettier)
        .arg("--stdin-filepath")
        .arg(path)
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run Prettier: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let input = text.to_string();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("failed");
        return Err(format!("Prettier: {}", first.trim()));
    }
    String::from_utf8(out.stdout).map_err(|_| "Prettier's output isn't UTF-8".into())
}

/// Serve one client until `exit` or its input ends.
pub fn serve(input: Box<dyn Read + Send>, output: Box<dyn Write + Send>) {
    let mut r = BufReader::new(input);
    let mut w = output;
    let mut root: Option<PathBuf> = None;
    let mut open: HashMap<String, String> = HashMap::new();
    while let Ok(Some(msg)) = read_message(&mut r) {
        let Some(method) = msg["method"].as_str() else {
            continue;
        };
        let p = &msg["params"];
        let answer: Result<Value, String> = match method {
            "exit" => return,
            "initialize" => {
                root = p["rootUri"].as_str().and_then(uri_to_path);
                Ok(json!({
                    "capabilities": {
                        "textDocumentSync": { "openClose": true, "change": 1 },
                        "documentFormattingProvider": true,
                    },
                    "serverInfo": { "name": "Prettier (OxIDE)" },
                }))
            }
            "shutdown" => Ok(Value::Null),
            "textDocument/didOpen" => {
                if let (Some(uri), Some(text)) = (
                    p["textDocument"]["uri"].as_str(),
                    p["textDocument"]["text"].as_str(),
                ) {
                    open.insert(uri.to_string(), text.to_string());
                }
                continue;
            }
            "textDocument/didChange" => {
                if let (Some(uri), Some(text)) = (
                    p["textDocument"]["uri"].as_str(),
                    p["contentChanges"]
                        .as_array()
                        .and_then(|c| c.last())
                        .and_then(|c| c["text"].as_str()),
                ) {
                    open.insert(uri.to_string(), text.to_string());
                }
                continue;
            }
            "textDocument/didClose" => {
                if let Some(uri) = p["textDocument"]["uri"].as_str() {
                    open.remove(uri);
                }
                continue;
            }
            "textDocument/formatting" => {
                let uri = p["textDocument"]["uri"].as_str().unwrap_or("");
                match (uri_to_path(uri), open.get(uri), root.as_ref()) {
                    (Some(file), Some(text), Some(dir)) => {
                        format(dir, &file, text).map(|formatted| whole_edit(text, formatted))
                    }
                    _ => Err("not open".into()),
                }
            }
            _ if msg.get("id").is_none() => continue,
            _ => Err(format!("{method} isn't supported")),
        };
        let Some(id) = msg.get("id") else { continue };
        let reply = match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(message) => json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32603, "message": message },
            }),
        };
        if write_message(&mut w, &reply).is_err() {
            return;
        }
    }
}

/// One edit replacing all of `text` with `formatted` (none if the same).
fn whole_edit(text: &str, formatted: String) -> Value {
    if formatted == text {
        return json!([]);
    }
    let lines = text.split('\n').count() as u64;
    json!([{
        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": lines, "character": 0 } },
        "newText": formatted,
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prettier_is_wanted_where_installed_and_configured() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-prettier-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap();
        assert!(!wanted(&dir));
        std::fs::write(dir.join("node_modules/.bin/prettier"), "").unwrap();
        assert!(!wanted(&dir), "installed, not configured");
        std::fs::write(dir.join("package.json"), "{\"prettier\": {}}").unwrap();
        assert!(wanted(&dir));
        assert_eq!(whole_edit("a\nb", "a\nb".into()), json!([]));
        assert_eq!(
            whole_edit("a\nb", "c\n".into())[0]["range"]["end"]["line"],
            2
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
