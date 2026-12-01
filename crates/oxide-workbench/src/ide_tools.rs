//! The IDE's tools for agents (S11, D-692), as IntelliJ's MCP server
//! offers them, by the same names: code intelligence (problems, symbols,
//! call hierarchy, rename, reformat, build, the project's modules and
//! dependencies), running (run configurations and their run points, a
//! command in the Terminal) and the editor, files, version control and
//! search.
//!
//! Each runs the IDE's own machinery: the language servers the editor
//! uses (a file no editor has open is opened in a hidden editor, so its
//! server knows it), Build Project, the format run behind Reformat File,
//! the Run and Terminal windows, Find in Files' index, Local History for
//! every write. Calls that wait (on a server, a build, a run) are kept as
//! [`Wait`]s and answered when they're done or out of time.
//!
//! Positions are 1-based lines and columns (characters), as IntelliJ's
//! tools take them. Paths are absolute or relative to the project; tools
//! that write stay inside it. Running something asks you first unless
//! Settings ▸ Tools ▸ MCP Server's brave mode is on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_ui::kit::{WidgetId, WidgetTree};
use serde_json::{Value, json};

use crate::Workbench;
use crate::agent_tools::{ToolCall, text};

/// How to use them: given to agents with the server.
pub const INSTRUCTIONS: &str = "The IDE's tools work on the project open in OxIDE, with what \
the IDE knows: use them to check your work deterministically. `get_file_problems` and \
`lint_files` give a file's errors and warnings from its language server (as the editor shows \
them); `build_project` builds the project and answers with the compiler's messages; \
`get_symbol_info` gives the documentation and declaration of the symbol at a position; \
`search_symbol` finds declarations by name; `analyze_calls` gives a function's callers or \
callees; `rename_refactoring` renames a symbol everywhere it's used; `reformat_file` and \
`optimize_imports` format a file as the IDE does. `get_run_configurations` lists the run \
configurations and a file's run points; `execute_run_configuration` runs one and \
`execute_terminal_command` runs a shell command in the IDE's Terminal, both answering with the \
output and exit code (the user may be asked first). `search_text`, `search_regex` and \
`search_file` search the project through the IDE's index; `read_file`, `list_directory_tree`, \
`create_new_file`, `replace_text_in_file` and `apply_patch` read and change files (unsaved \
editor text included; Local History keeps what they were); `get_all_open_file_paths` and \
`open_file_in_editor` show what the user is looking at; `get_repositories` and `git_status` \
give version control's state. Lines and columns are 1-based.";

fn file_arg(what: &str) -> Value {
    json!({ "type": "string", "description": what })
}

fn int_arg(what: &str) -> Value {
    json!({ "type": "integer", "description": what })
}

fn tool(name: &str, description: &str, props: Value, required: &[&str], read_only: bool) -> Value {
    let mut t = json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": props, "required": required },
    });
    if read_only {
        t["annotations"] = json!({ "readOnlyHint": true });
    }
    t
}

/// The tools' descriptions, for `tools/list`.
pub fn tools() -> Vec<Value> {
    let file = || file_arg("The file: absolute, or relative to the project.");
    let line = || int_arg("1-based line.");
    let column = || int_arg("1-based column (characters).");
    let timeout = || int_arg("Milliseconds to wait at most (the default suits most calls).");
    vec![
        // Code intelligence.
        tool(
            "get_file_problems",
            "A file's errors and warnings from its language server, as the editor shows them, with each one's line, column and the line's text.",
            json!({ "filePath": file(), "errorsOnly": { "type": "boolean", "description": "Errors only (default false)." }, "timeout": timeout() }),
            &["filePath"],
            true,
        ),
        tool(
            "lint_files",
            "The problems in several files at once (errors, warnings, and with minSeverity \"info\" the rest).",
            json!({
                "filePaths": { "type": "array", "items": { "type": "string" }, "description": "The files: absolute, or relative to the project." },
                "minSeverity": { "type": "string", "enum": ["error", "warning", "info"], "description": "The least severe kind to give (default warning)." },
                "timeout": timeout(),
            }),
            &["filePaths"],
            true,
        ),
        tool(
            "build_project",
            "Build the project as Build ▸ Build Project does and answer with whether it succeeded and the compiler's errors and warnings (file, line, column, message).",
            json!({ "timeout": timeout() }),
            &[],
            false,
        ),
        tool(
            "get_symbol_info",
            "The documentation and declaration of the symbol at a position (Quick Documentation and Go to Declaration).",
            json!({ "filePath": file(), "line": line(), "column": column() }),
            &["filePath", "line", "column"],
            true,
        ),
        tool(
            "search_symbol",
            "Find declarations (types, functions, constants…) by name across the project and its libraries, as Go to Symbol does.",
            json!({ "q": { "type": "string", "description": "The name, or part of it." }, "limit": int_arg("At most this many (default 50).") }),
            &["q"],
            true,
        ),
        tool(
            "analyze_calls",
            "The call hierarchy of the function at a position: its callers or its callees, a few levels deep.",
            json!({
                "filePath": file(), "line": line(), "column": column(),
                "direction": { "type": "string", "enum": ["callers", "callees"], "description": "Default callers." },
                "depth": int_arg("Levels (1 to 5, default 2)."),
            }),
            &["filePath", "line", "column"],
            true,
        ),
        tool(
            "rename_refactoring",
            "Rename a symbol (a variable, function, type, field…) and every reference to it across the project, as Refactor ▸ Rename does; the files are saved.",
            json!({
                "pathInProject": file(),
                "symbolName": { "type": "string", "description": "The symbol's current name, declared or used in this file." },
                "newName": { "type": "string" },
                "line": int_arg("The line it's on, when the name is in the file more than once (optional)."),
            }),
            &["pathInProject", "symbolName", "newName"],
            false,
        ),
        tool(
            "reformat_file",
            "Reformat a file as Code ▸ Reformat File does (the language's formatter), and save it.",
            json!({ "path": file() }),
            &["path"],
            false,
        ),
        tool(
            "optimize_imports",
            "Remove unused imports and order the rest, as Code ▸ Optimize Imports does, and save the file.",
            json!({ "path": file() }),
            &["path"],
            false,
        ),
        tool(
            "get_project_modules",
            "The project's modules (its packages or crates), with their folders, as the build tool sees them.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "get_project_dependencies",
            "The project's dependencies (libraries and their versions), as the build tool resolves them.",
            json!({}),
            &[],
            true,
        ),
        // Running.
        tool(
            "get_run_configurations",
            "The run configurations (name, type, command line), and with filePath that file's run points (the ▶s in its gutter: mains, tests) with their lines.",
            json!({ "filePath": file_arg("A file whose run points to list (optional).") }),
            &[],
            true,
        ),
        tool(
            "execute_run_configuration",
            "Run a run configuration (by name, or a file's run point by filePath and line) in the Run window, wait for it to end, and answer with its exit code and output. Arguments, environment variables and the folder can be changed for this run only.",
            json!({
                "configurationName": { "type": "string" },
                "filePath": file_arg("A file with a run point (with line), instead of a name."),
                "line": int_arg("The run point's 1-based line."),
                "programArguments": { "type": "string", "description": "Arguments added for this run." },
                "envs": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Environment variables for this run." },
                "workingDirectory": { "type": "string" },
                "timeout": int_arg("Milliseconds to wait for it to end (default 120000); it goes on running after."),
                "maxLinesCount": int_arg("At most this many lines of output, the last ones (default 1000)."),
            }),
            &[],
            false,
        ),
        tool(
            "execute_terminal_command",
            "Run a shell command in a tab of the IDE's Terminal, in the project's folder, wait for it to end and answer with its exit code and output.",
            json!({
                "command": { "type": "string" },
                "timeout": int_arg("Milliseconds to wait (default 120000); it goes on running after."),
                "maxLinesCount": int_arg("At most this many lines of output (default 1000)."),
                "truncateMode": { "type": "string", "enum": ["START", "END", "MIDDLE", "NONE"], "description": "Which lines to drop when there are too many (default START: keep the end)." },
            }),
            &["command"],
            false,
        ),
        // Editor, files, version control and search.
        tool(
            "get_all_open_file_paths",
            "The files open in the editor, the active one first.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "open_file_in_editor",
            "Open a file in the editor, at a line and column if given.",
            json!({ "filePath": file(), "line": line(), "column": column() }),
            &["filePath"],
            false,
        ),
        tool(
            "list_directory_tree",
            "A folder's files and folders as a tree (excluded folders left out).",
            json!({ "directoryPath": file_arg("The folder (default the project's)."), "maxDepth": int_arg("Levels (default 3).") }),
            &[],
            true,
        ),
        tool(
            "search_text",
            "Find text in the project's files through the IDE's index (unsaved editor text included): each match's file, line, column and line.",
            json!({
                "q": { "type": "string" },
                "paths": { "type": "array", "items": { "type": "string" }, "description": "Globs the files must match (e.g. \"src/**/*.rs\"); `!` before one leaves files out." },
                "caseSensitive": { "type": "boolean", "description": "Default true." },
                "limit": int_arg("At most this many matches (default 200)."),
            }),
            &["q"],
            true,
        ),
        tool(
            "search_regex",
            "Find a regular expression in the project's files through the IDE's index: each match's file, line, column and line.",
            json!({
                "q": { "type": "string", "description": "The expression (Rust's regex syntax)." },
                "paths": { "type": "array", "items": { "type": "string" } },
                "caseSensitive": { "type": "boolean" },
                "limit": int_arg("At most this many matches (default 200)."),
            }),
            &["q"],
            true,
        ),
        tool(
            "search_file",
            "Find the project's files by a glob on their paths (\"**/*.toml\") or a part of their names.",
            json!({
                "q": { "type": "string" },
                "paths": { "type": "array", "items": { "type": "string" } },
                "limit": int_arg("At most this many (default 200)."),
            }),
            &["q"],
            true,
        ),
        tool(
            "read_file",
            "Read a file's text as the IDE has it (an editor's unsaved text, a library's source), with line numbers; a range of lines if asked.",
            json!({
                "file_path": file(),
                "start_line": int_arg("The first line (default 1)."),
                "max_lines": int_arg("At most this many lines (default 2000)."),
            }),
            &["file_path"],
            true,
        ),
        tool(
            "create_new_file",
            "Create a file in the project with the given text (folders made as needed). Fails if it exists unless overwrite is true.",
            json!({ "pathInProject": file(), "text": { "type": "string" }, "overwrite": { "type": "boolean" } }),
            &["pathInProject"],
            false,
        ),
        tool(
            "replace_text_in_file",
            "Replace text in a file (open editors take the change; Local History keeps the old text).",
            json!({
                "pathInProject": file(),
                "oldText": { "type": "string" },
                "newText": { "type": "string" },
                "replaceAll": { "type": "boolean", "description": "Every occurrence (default true), else the first." },
                "caseSensitive": { "type": "boolean", "description": "Default true." },
            }),
            &["pathInProject", "oldText", "newText"],
            false,
        ),
        tool(
            "apply_patch",
            "Apply a unified diff (as `git diff` makes, one or more files; new and deleted files too) to the project's files, as they are in the editor.",
            json!({ "patch": { "type": "string" } }),
            &["patch"],
            false,
        ),
        tool(
            "get_repositories",
            "The project's version control repositories: each one's folder, its current branch and its remotes.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "git_status",
            "The files changed in the working tree (modified, added, deleted, untracked, conflicted), and the current branch.",
            json!({}),
            &[],
            true,
        ),
    ]
}

/// How a run's (or command's) output is cut to `max` lines.
pub fn truncate_lines(text: &str, max: usize, mode: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if max == 0 || lines.len() <= max || mode.eq_ignore_ascii_case("NONE") {
        return text.to_string();
    }
    let dropped = lines.len() - max;
    let note = format!("[{dropped} lines left out]");
    match mode.to_ascii_uppercase().as_str() {
        "END" => format!("{}\n{note}", lines[..max].join("\n")),
        "MIDDLE" => {
            let head = max / 2;
            let tail = max - head;
            format!(
                "{}\n{note}\n{}",
                lines[..head].join("\n"),
                lines[lines.len() - tail..].join("\n")
            )
        }
        _ => format!("{note}\n{}", lines[lines.len() - max..].join("\n")),
    }
}

/// A glob over paths (`**`, `*`, `?`, `{a,b}`) as a regex, matched
/// against the whole relative path; one without `/` also matches a file
/// name anywhere.
pub fn glob(pattern: &str) -> Option<regex::Regex> {
    let p = pattern.trim().trim_start_matches("./");
    let mut re = String::from("^");
    if !p.contains('/') {
        re.push_str("(?:.*/)?");
    }
    let chars: Vec<char> = p.chars().collect();
    let mut i = 0;
    let mut braces = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '*' if chars.get(i + 1) == Some(&'*') => {
                i += 1;
                if chars.get(i + 1) == Some(&'/') {
                    i += 1;
                    re.push_str("(?:.*/)?");
                } else {
                    re.push_str(".*");
                }
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            '{' => {
                braces += 1;
                re.push_str("(?:");
            }
            '}' if braces > 0 => {
                braces -= 1;
                re.push(')');
            }
            ',' if braces > 0 => re.push('|'),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    regex::Regex::new(&re).ok()
}

/// Whether `rel` passes `paths` (globs; `!` leaves out). No globs: all.
pub fn path_allowed(rel: &str, paths: &[String]) -> bool {
    let (outs, ins): (Vec<&String>, Vec<&String>) = paths.iter().partition(|p| p.starts_with('!'));
    let matches = |g: &str| glob(g).is_some_and(|r| r.is_match(rel));
    (ins.is_empty() || ins.iter().any(|g| matches(g)))
        && !outs.iter().any(|g| matches(g.trim_start_matches('!')))
}

/// A folder's tree, `maxDepth` levels, folders first, as `tree` prints
/// it; `skip` leaves out excluded folders (by relative path). At most
/// `limit` entries.
pub fn dir_tree(
    dir: &Path,
    root: &Path,
    depth: usize,
    skip: &dyn Fn(&str) -> bool,
    limit: usize,
) -> String {
    fn walk(
        dir: &Path,
        root: &Path,
        prefix: &str,
        depth: usize,
        skip: &dyn Fn(&str) -> bool,
        out: &mut Vec<String>,
        limit: usize,
    ) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<(bool, String, PathBuf)> = rd
            .flatten()
            .map(|e| {
                let p = e.path();
                (!p.is_dir(), e.file_name().to_string_lossy().into_owned(), p)
            })
            .filter(|(_, n, p)| {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .into_owned();
                n != ".git" && !skip(&rel)
            })
            .collect();
        entries.sort();
        let n = entries.len();
        for (i, (file, name, path)) in entries.into_iter().enumerate() {
            if out.len() >= limit {
                out.push(format!("{prefix}… (more left out)"));
                return;
            }
            let last = i + 1 == n;
            let branch = if last { "└── " } else { "├── " };
            out.push(format!(
                "{prefix}{branch}{name}{}",
                if file { "" } else { "/" }
            ));
            if !file && depth > 1 {
                let next = format!("{prefix}{}", if last { "    " } else { "│   " });
                walk(&path, root, &next, depth - 1, skip, out, limit);
            }
        }
    }
    let mut out = vec![format!(
        "{}/",
        dir.strip_prefix(root)
            .ok()
            .filter(|r| !r.as_os_str().is_empty())
            .map_or_else(|| dir.display().to_string(), |r| r.display().to_string())
    )];
    walk(dir, root, "", depth.max(1), skip, &mut out, limit);
    out.join("\n")
}

/// One file's part of a unified diff: its old and new paths (`None`:
/// /dev/null) and its hunks.
#[derive(Clone, Debug, PartialEq)]
pub struct FilePatch {
    pub old: Option<String>,
    pub new: Option<String>,
    pub hunks: Vec<Hunk>,
}

/// A hunk: where it starts in the old text (1-based) and its lines
/// (' ', '-', '+' then the text).
#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub old_start: usize,
    pub lines: Vec<(char, String)>,
}

/// Parse a unified diff (git's or diff -u's).
pub fn parse_patch(patch: &str) -> Result<Vec<FilePatch>, String> {
    let strip = |p: &str| -> Option<String> {
        let p = p.split('\t').next().unwrap_or(p).trim();
        if p == "/dev/null" {
            return None;
        }
        Some(
            p.strip_prefix("a/")
                .or_else(|| p.strip_prefix("b/"))
                .unwrap_or(p)
                .to_string(),
        )
    };
    let mut files: Vec<FilePatch> = Vec::new();
    let mut lines = patch.lines().peekable();
    while let Some(l) = lines.next() {
        if let Some(old) = l.strip_prefix("--- ") {
            let Some(new) = lines.peek().and_then(|n| n.strip_prefix("+++ ")) else {
                continue;
            };
            let new = strip(new);
            lines.next();
            files.push(FilePatch {
                old: strip(old),
                new,
                hunks: Vec::new(),
            });
        } else if let Some(h) = l.strip_prefix("@@ ") {
            let f = files.last_mut().ok_or("a hunk before any file's header")?;
            let old = h
                .split_whitespace()
                .next()
                .and_then(|s| s.strip_prefix('-'))
                .ok_or_else(|| format!("bad hunk header: {l}"))?;
            let (start, count) = match old.split_once(',') {
                Some((s, c)) => (s.parse::<usize>().ok(), c.parse::<usize>().ok()),
                None => (old.parse::<usize>().ok(), Some(1)),
            };
            let (Some(start), Some(_)) = (start, count) else {
                return Err(format!("bad hunk header: {l}"));
            };
            let mut body = Vec::new();
            while let Some(n) = lines.peek() {
                if n.starts_with("@@ ") || n.starts_with("--- ") || n.starts_with("diff ") {
                    break;
                }
                let n = lines.next().unwrap_or_default();
                if n.starts_with('\\') {
                    continue;
                }
                let (k, rest) = match n.chars().next() {
                    Some(c @ (' ' | '-' | '+')) => (c, &n[1..]),
                    // An empty context line some tools write as nothing.
                    None => (' ', ""),
                    Some(_) => break,
                };
                body.push((k, rest.to_string()));
            }
            f.hunks.push(Hunk {
                old_start: start,
                lines: body,
            });
        }
    }
    if files.is_empty() {
        return Err("no file in the patch (it needs `---` and `+++` lines)".into());
    }
    Ok(files)
}

/// Apply `hunks` to `text`: each hunk's old lines are looked for where it
/// says, then nearby, then anywhere after the previous one.
pub fn apply_hunks(text: &str, hunks: &[Hunk]) -> Result<String, String> {
    let ends_nl = text.ends_with('\n') || text.is_empty();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut shift: isize = 0;
    let mut from = 0usize;
    for (k, h) in hunks.iter().enumerate() {
        let old: Vec<&str> = h
            .lines
            .iter()
            .filter(|(c, _)| *c != '+')
            .map(|(_, t)| t.as_str())
            .collect();
        let new: Vec<String> = h
            .lines
            .iter()
            .filter(|(c, _)| *c != '-')
            .map(|(_, t)| t.clone())
            .collect();
        let fits = |at: usize| {
            at + old.len() <= lines.len()
                && lines[at..at + old.len()]
                    .iter()
                    .zip(&old)
                    .all(|(a, b)| a.trim_end() == b.trim_end())
        };
        let want = ((h.old_start.max(1) - 1) as isize + shift).max(0) as usize;
        let want = if old.is_empty() {
            (h.old_start as isize + shift).max(0) as usize
        } else {
            want
        };
        let at = if old.is_empty() {
            Some(want.min(lines.len()))
        } else if fits(want) {
            Some(want)
        } else {
            (1..=200)
                .flat_map(|d| [want.checked_sub(d), Some(want + d)])
                .flatten()
                .find(|&a| a >= from && fits(a))
                .or_else(|| (from..lines.len()).find(|&a| fits(a)))
        };
        let Some(at) = at else {
            return Err(format!(
                "hunk {} (at line {}) doesn't match the text",
                k + 1,
                h.old_start
            ));
        };
        lines.splice(at..at + old.len(), new.iter().cloned());
        shift += new.len() as isize - old.len() as isize;
        from = at + new.len();
    }
    let mut out = lines.join("\n");
    if ends_nl && !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

/// A hover's contents as Markdown (MarkupContent, MarkedString or a
/// list of them).
pub fn hover_text(v: &Value) -> String {
    let one = |c: &Value| -> String {
        match c {
            Value::String(s) => s.clone(),
            Value::Object(o) => match (o.get("language"), o.get("value")) {
                (Some(l), Some(v)) => format!(
                    "```{}\n{}\n```",
                    l.as_str().unwrap_or(""),
                    v.as_str().unwrap_or("")
                ),
                (_, Some(v)) => v.as_str().unwrap_or("").to_string(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    };
    match &v["contents"] {
        Value::Array(a) => a.iter().map(one).collect::<Vec<_>>().join("\n\n"),
        c => one(c),
    }
}

/// LSP's symbol kinds, by number.
pub fn symbol_kind(k: u64) -> &'static str {
    const KINDS: [&str; 26] = [
        "file",
        "module",
        "namespace",
        "package",
        "class",
        "method",
        "property",
        "field",
        "constructor",
        "enum",
        "interface",
        "function",
        "variable",
        "constant",
        "string",
        "number",
        "boolean",
        "array",
        "object",
        "key",
        "null",
        "enum member",
        "struct",
        "event",
        "operator",
        "type parameter",
    ];
    KINDS
        .get((k as usize).wrapping_sub(1))
        .copied()
        .unwrap_or("symbol")
}

/// A location (`uri`, `range`) as `path:line:col`, relative to `root`.
pub fn place(root: &Path, uri: &str, range: &Value) -> String {
    let path = oxide_lsp::uri_to_path(uri).unwrap_or_else(|| PathBuf::from(uri));
    let rel = path
        .strip_prefix(root)
        .unwrap_or(&path)
        .display()
        .to_string();
    format!(
        "{rel}:{}:{}",
        range["start"]["line"].as_u64().unwrap_or(0) + 1,
        range["start"]["character"].as_u64().unwrap_or(0) + 1
    )
}

/// Where `name` is declared in a `textDocument/documentSymbol` answer
/// (nested symbols, or flat SymbolInformation): the start of its name,
/// the one on `line` (0-based) if there are several.
pub fn find_symbol(answer: &Value, name: &str, line: Option<u32>) -> Option<(u32, u32)> {
    let mut found: Vec<(u32, u32)> = Vec::new();
    fn walk(v: &Value, name: &str, found: &mut Vec<(u32, u32)>) {
        for s in v.as_array().into_iter().flatten() {
            if s["name"].as_str() == Some(name) {
                let r = if s["selectionRange"].is_object() {
                    &s["selectionRange"]
                } else {
                    &s["location"]["range"]
                };
                if let (Some(l), Some(c)) = (
                    r["start"]["line"].as_u64(),
                    r["start"]["character"].as_u64(),
                ) {
                    found.push((l as u32, c as u32));
                }
            }
            walk(&s["children"], name, found);
        }
    }
    walk(answer, name, &mut found);
    match line {
        Some(l) => found.iter().find(|f| f.0 == l).or(found.first()).copied(),
        None => found.first().copied(),
    }
}

/// Where `name` stands as a whole word in `text` (0-based line, char
/// column), on `line` if given.
pub fn find_word(text: &str, name: &str, line: Option<usize>) -> Option<(usize, usize)> {
    if name.is_empty() {
        return None;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    for (n, l) in text.lines().enumerate() {
        if line.is_some_and(|want| want != n) {
            continue;
        }
        let mut from = 0;
        while let Some(i) = l[from..].find(name) {
            let at = from + i;
            let before = l[..at].chars().next_back();
            let after = l[at + name.len()..].chars().next();
            if !before.is_some_and(word) && !after.is_some_and(word) {
                return Some((n, l[..at].chars().count()));
            }
            from = at + name.len();
        }
    }
    None
}

/// What a tool call is waiting for.
pub(crate) enum Wait {
    /// Files' servers, then their problems.
    Problems {
        call: ToolCall,
        files: Vec<(PathBuf, WidgetId)>,
        min: oxide_lsp::Severity,
        stage: ProblemStage,
        since: Instant,
        limit: Duration,
    },
    /// A file's server, then a request, then what to do with its answer.
    Lsp {
        call: ToolCall,
        editor: WidgetId,
        path: PathBuf,
        job: LspJob,
        asked: Vec<(usize, oxide_lsp::RequestId)>,
        got: Vec<Option<Value>>,
        since: Instant,
    },
    /// Workspace symbols from every running server.
    Symbols {
        call: ToolCall,
        query: String,
        limit: usize,
        /// A file opened to start a server, while none runs.
        starting: Option<WidgetId>,
        asked: Vec<(usize, oxide_lsp::RequestId)>,
        got: Vec<Value>,
        since: Instant,
    },
    /// The format run on a file (Reformat File, Optimize Imports).
    Format {
        call: ToolCall,
        editor: WidgetId,
        path: PathBuf,
        before: String,
        started: bool,
        reformat: bool,
        since: Instant,
    },
    Build {
        call: ToolCall,
        tag: u64,
        since: Instant,
        limit: Duration,
    },
    Run {
        call: ToolCall,
        name: String,
        started: bool,
        since: Instant,
        limit: Duration,
        lines: usize,
    },
    Terminal {
        call: ToolCall,
        tag: u64,
        since: Instant,
        limit: Duration,
        lines: usize,
        mode: String,
    },
    /// Asking whether to run something (not in brave mode).
    Confirm {
        call: ToolCall,
        overlay: WidgetId,
        choice: std::rc::Rc<std::cell::Cell<Option<usize>>>,
        brave: std::rc::Rc<std::cell::Cell<bool>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ProblemStage {
    /// The servers starting and settling.
    Opening,
    /// Told the files are saved (when), checking them; idle since.
    Checking(Instant, Option<Instant>),
    /// Asked again; their answers awaited.
    Pulled,
}

/// What an LSP call does with its answers.
#[derive(Clone, Debug)]
pub(crate) enum LspJob {
    /// Quick documentation and the declaration (two requests).
    Info { at: (u32, u32) },
    /// The file's symbols to find the name, then the rename.
    Rename {
        name: String,
        line: Option<usize>,
        new_name: String,
        renaming: bool,
    },
    /// Call hierarchy: the item, then its callers or callees, level by
    /// level.
    Calls {
        at: (u32, u32),
        callers: bool,
        depth: usize,
        nodes: Vec<CallNode>,
        /// The node each pending ask expands.
        expanding: Vec<usize>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct CallNode {
    pub item: Value,
    pub level: usize,
    pub children: Vec<usize>,
    /// Its callers (or callees) have been asked for.
    pub done: bool,
}

/// How long a server may take to start and settle for a call.
const SERVER_WAIT: Duration = Duration::from_secs(60);
/// A file without a server is known after this.
const OPEN_WAIT: Duration = Duration::from_secs(3);

fn num(v: &Value, key: &str) -> Option<u64> {
    v[key]
        .as_u64()
        .or_else(|| v[key].as_str()?.trim().parse().ok())
}

fn severity_name(s: oxide_lsp::Severity) -> &'static str {
    match s {
        oxide_lsp::Severity::Error => "error",
        oxide_lsp::Severity::Warning => "warning",
        oxide_lsp::Severity::Information => "info",
        oxide_lsp::Severity::Hint => "hint",
    }
}

fn rank(s: oxide_lsp::Severity) -> u8 {
    match s {
        oxide_lsp::Severity::Error => 0,
        oxide_lsp::Severity::Warning => 1,
        oxide_lsp::Severity::Information => 2,
        oxide_lsp::Severity::Hint => 3,
    }
}

impl Workbench {
    /// Answer a tool call, to whoever made it (an agent over ACP, or a
    /// client of the network server).
    pub(crate) fn answer_tool(&self, call: &ToolCall, result: Value) {
        match call.from {
            crate::agent_tools::Caller::Agent(_) => self.agents.answer_tool(call, result),
            crate::agent_tools::Caller::Remote(n) => {
                if let Some(tx) = self.remote_replies.borrow_mut().remove(&n) {
                    let _ = tx.send(result);
                }
            }
        }
    }

    fn tool_fail(&self, call: &ToolCall, why: impl Into<String>) {
        self.answer_tool(call, text(why, true));
    }

    /// A path an agent gave: absolute, or relative to the project.
    pub(crate) fn tool_path(&self, p: &str) -> PathBuf {
        let p = p.trim();
        let path = Path::new(p);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root_dir.join(p.trim_start_matches("./"))
        }
    }

    fn rel(&self, p: &Path) -> String {
        p.strip_prefix(&self.root_dir)
            .unwrap_or(p)
            .display()
            .to_string()
    }

    /// Whether `p` is in the project (for writing).
    fn in_project(&self, p: &Path) -> bool {
        let canon = |x: &Path| std::fs::canonicalize(x).unwrap_or_else(|_| x.to_path_buf());
        let root = canon(&self.root_dir);
        // A file that doesn't exist yet: its nearest folder that does.
        let mut probe = p.to_path_buf();
        let mut tail = Vec::new();
        while !probe.exists() {
            let Some(name) = probe.file_name().map(|n| n.to_os_string()) else {
                break;
            };
            tail.push(name);
            if !probe.pop() {
                break;
            }
        }
        let mut real = canon(&probe);
        for t in tail.into_iter().rev() {
            if t == ".." {
                return false;
            }
            real.push(t);
        }
        real.starts_with(&root)
    }

    /// The editor showing `path`, or a hidden one opened for the tools
    /// (its server learns of it on the next sync), its text as on disk.
    pub(crate) fn editor_for_tool(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
    ) -> Option<WidgetId> {
        if let Some((e, _)) = self.all_docs().into_iter().find(|(_, p)| p == path) {
            return Some(e);
        }
        if let Some(i) = self.tool_docs.iter().position(|(_, p, _)| p == path) {
            self.tool_docs[i].2 = Instant::now();
            let e = self.tool_docs[i].0;
            // The file may have changed on disk since (an agent's edit).
            if let Ok((disk, _)) = oxide_text::read_text(path)
                && let Some(v) = tree.get_mut_quiet::<EditorView>(e)
                && !v.is_dirty()
                && v.buffer.text() != disk
            {
                let now = v.buffer.text();
                let (range, with) = crate::commit_box::smallest_edit(&now, &disk);
                v.buffer.apply_edits(vec![(range, with)], 0);
                v.buffer.mark_saved();
            }
            return Some(e);
        }
        let (text, format) = oxide_text::read_text(path).ok()?;
        let mut view = EditorView::new(
            &text,
            Some(path.to_path_buf()),
            (self.highlighter_for)(path),
        );
        view.buffer.set_format(format);
        view.buffer.track_changes();
        view.buffer.mark_saved();
        let host = match self.tool_docs_host {
            Some(h) => h,
            None => {
                let root = tree.root()?;
                let h =
                    tree.add_child(root, oxide_ui::kit::widgets::Panel::new(Default::default()));
                tree.set_hidden(h, true);
                self.tool_docs_host = Some(h);
                h
            }
        };
        let e = tree.add_child(host, view);
        self.tool_docs.push((e, path.to_path_buf(), Instant::now()));
        Some(e)
    }

    /// Hidden editors no call has used for two minutes, closed.
    fn close_idle_tool_docs(&mut self, tree: &mut WidgetTree) {
        let busy: Vec<WidgetId> = self
            .tool_waits
            .iter()
            .flat_map(|w| match w {
                Wait::Problems { files, .. } => files.iter().map(|f| f.1).collect(),
                Wait::Lsp { editor, .. } | Wait::Format { editor, .. } => vec![*editor],
                Wait::Symbols { starting, .. } => starting.iter().copied().collect(),
                _ => Vec::new(),
            })
            .collect();
        let idle = Duration::from_secs(120);
        let gone: Vec<WidgetId> = self
            .tool_docs
            .extract_if(.., |(e, _, used)| {
                !busy.contains(e) && used.elapsed() >= idle
            })
            .map(|(e, ..)| e)
            .collect();
        for e in gone {
            tree.remove(e);
        }
    }

    /// The tools' hidden editors, with their files (for the servers).
    pub(crate) fn tool_doc_list(&self) -> Vec<(WidgetId, PathBuf)> {
        self.tool_docs
            .iter()
            .map(|(e, p, _)| (*e, p.clone()))
            .collect()
    }

    /// A 1-based line and column in `editor`'s text as LSP's position.
    fn lsp_position(
        tree: &mut WidgetTree,
        editor: WidgetId,
        line: u64,
        col: u64,
    ) -> Option<(u32, u32)> {
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let lines = e.buffer.rope().len_lines();
        let line = (line.max(1) as usize - 1).min(lines.saturating_sub(1));
        let at = e.buffer.line_col_to_char(line, col.max(1) as usize - 1);
        Some(e.buffer.utf16_position(at))
    }

    /// Run one of the IDE's tools (D-692). Unknown names are answered as
    /// errors.
    pub(crate) fn run_ide_tool(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let a = call.arguments.clone();
        let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
        let timeout = |default: u64| {
            Duration::from_millis(
                num(&a, "timeout")
                    .unwrap_or(default)
                    .clamp(1_000, 3_600_000),
            )
        };
        let now = Instant::now();
        match call.name.as_str() {
            "get_file_problems" | "lint_files" => {
                let paths: Vec<String> = if call.name == "lint_files" {
                    a["filePaths"]
                        .as_array()
                        .map(|v| {
                            v.iter()
                                .filter_map(|p| p.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    vec![s("filePath")]
                };
                if paths.iter().all(|p| p.trim().is_empty()) {
                    return self.tool_fail(&call, "Say which file (`filePath`).");
                }
                let min = if a["errorsOnly"].as_bool() == Some(true) {
                    oxide_lsp::Severity::Error
                } else {
                    match a["minSeverity"].as_str() {
                        Some("error") => oxide_lsp::Severity::Error,
                        Some("info") => oxide_lsp::Severity::Hint,
                        _ if call.name == "lint_files" => oxide_lsp::Severity::Warning,
                        _ => oxide_lsp::Severity::Hint,
                    }
                };
                let mut files = Vec::new();
                for p in paths {
                    let path = self.tool_path(&p);
                    if !path.is_file() {
                        return self.tool_fail(&call, format!("{p}: no such file."));
                    }
                    match self.editor_for_tool(tree, &path) {
                        Some(e) => files.push((path, e)),
                        None => return self.tool_fail(&call, format!("{p}: can't read it.")),
                    }
                }
                self.tool_waits.push(Wait::Problems {
                    call,
                    files,
                    min,
                    stage: ProblemStage::Opening,
                    since: now,
                    limit: timeout(60_000),
                });
            }
            "build_project" => {
                let Some(b) = self.project_builds.iter().find_map(|b| b(&self.settings)) else {
                    return self.tool_fail(
                        &call,
                        "Nothing builds this project (no build tool found for it).",
                    );
                };
                self.tool_tag += 1;
                let tag = self.tool_tag;
                self.start_build(b, crate::builds::Purpose::Tool(tag));
                self.tool_waits.push(Wait::Build {
                    call,
                    tag,
                    since: now,
                    limit: timeout(600_000),
                });
            }
            "get_symbol_info" | "analyze_calls" => {
                let path = self.tool_path(&s("filePath"));
                let Some(editor) = path
                    .is_file()
                    .then(|| self.editor_for_tool(tree, &path))
                    .flatten()
                else {
                    return self.tool_fail(&call, format!("{}: no such file.", s("filePath")));
                };
                let (Some(line), Some(col)) = (num(&a, "line"), num(&a, "column")) else {
                    return self.tool_fail(&call, "Say where (`line` and `column`, 1-based).");
                };
                let Some(at) = Self::lsp_position(tree, editor, line, col) else {
                    return self.tool_fail(&call, "Can't read the file.");
                };
                let job = if call.name == "get_symbol_info" {
                    LspJob::Info { at }
                } else {
                    LspJob::Calls {
                        at,
                        callers: a["direction"].as_str() != Some("callees"),
                        depth: num(&a, "depth").unwrap_or(2).clamp(1, 5) as usize,
                        nodes: Vec::new(),
                        expanding: Vec::new(),
                    }
                };
                self.tool_waits.push(Wait::Lsp {
                    call,
                    editor,
                    path,
                    job,
                    asked: Vec::new(),
                    got: Vec::new(),
                    since: now,
                });
            }
            "rename_refactoring" => {
                let path = self.tool_path(&s("pathInProject"));
                let (name, new_name) = (s("symbolName"), s("newName"));
                if name.trim().is_empty() || new_name.trim().is_empty() {
                    return self.tool_fail(
                        &call,
                        "Say what to rename (`symbolName`) and to what (`newName`).",
                    );
                }
                if !self.in_project(&path) {
                    return self.tool_fail(&call, "Only files in the project can be refactored.");
                }
                let Some(editor) = path
                    .is_file()
                    .then(|| self.editor_for_tool(tree, &path))
                    .flatten()
                else {
                    return self.tool_fail(&call, format!("{}: no such file.", s("pathInProject")));
                };
                let line = num(&a, "line").map(|l| l.max(1) as usize - 1);
                self.tool_waits.push(Wait::Lsp {
                    call,
                    editor,
                    path,
                    job: LspJob::Rename {
                        name: name.trim().to_string(),
                        line,
                        new_name: new_name.trim().to_string(),
                        renaming: false,
                    },
                    asked: Vec::new(),
                    got: Vec::new(),
                    since: now,
                });
            }
            "search_symbol" => {
                let q = s("q");
                if q.trim().is_empty() {
                    return self.tool_fail(&call, "Say what to find (`q`).");
                }
                let limit = num(&a, "limit").unwrap_or(50).clamp(1, 500) as usize;
                // No server running yet: a file of the project that has
                // one is opened, so its server starts.
                let starting = if self.analysis.running_servers().is_empty() {
                    let file = self
                        .all_docs()
                        .into_iter()
                        .map(|(_, p)| p)
                        .find(|p| self.analysis.serves(p))
                        .or_else(|| {
                            self.search
                                .files()
                                .unwrap_or_default()
                                .into_iter()
                                .find(|p| self.analysis.serves(p))
                        });
                    match file {
                        Some(f) => self.editor_for_tool(tree, &f),
                        None => {
                            return self.tool_fail(
                                &call,
                                "No language server serves this project's files.",
                            );
                        }
                    }
                } else {
                    None
                };
                self.tool_waits.push(Wait::Symbols {
                    call,
                    query: q.trim().to_string(),
                    limit,
                    starting,
                    asked: Vec::new(),
                    got: Vec::new(),
                    since: now,
                });
            }
            "reformat_file" | "optimize_imports" => {
                let path = self.tool_path(&s("path"));
                if !self.in_project(&path) {
                    return self.tool_fail(&call, "Only files in the project can be changed.");
                }
                let Some(editor) = path
                    .is_file()
                    .then(|| self.editor_for_tool(tree, &path))
                    .flatten()
                else {
                    return self.tool_fail(&call, format!("{}: no such file.", s("path")));
                };
                let before = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .map(|e| e.buffer.text())
                    .unwrap_or_default();
                self.tool_waits.push(Wait::Format {
                    call: call.clone(),
                    editor,
                    path,
                    before,
                    started: false,
                    reformat: call.name == "reformat_file",
                    since: now,
                });
            }
            "get_project_modules" | "get_project_dependencies" => {
                let Some(model) = self.project_models.first().cloned() else {
                    return self
                        .tool_fail(&call, "No build tool describes this project's modules.");
                };
                let modules = call.name == "get_project_modules";
                let root = self.root_dir.clone();
                let tx = self.tool_results.0.clone();
                let wake = self.waker.clone();
                std::thread::spawn(move || {
                    let r = if modules {
                        (model.modules)(&root)
                    } else {
                        (model.dependencies)(&root)
                    };
                    let v = match r {
                        Ok(t) => text(t, false),
                        Err(e) => text(e, true),
                    };
                    let _ = tx.send((call, v));
                    if let Some(w) = wake {
                        w.wake();
                    }
                });
            }
            "get_run_configurations" => {
                let mut out = String::from("Run configurations:\n");
                if self.run_configs.list.is_empty() {
                    out.push_str("  (none)\n");
                }
                for c in &self.run_configs.list {
                    let line = self
                        .run_configs
                        .command(&self.root_dir, c)
                        .map(|r| {
                            std::iter::once(r.program)
                                .chain(r.args)
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_else(|e| format!("(can't run: {e})"));
                    let kind = self
                        .run_configs
                        .kind(&c.kind)
                        .map_or(c.kind.as_str(), |t| t.name);
                    out.push_str(&format!("- {} [{kind}]: {line}\n", c.name));
                }
                let file = s("filePath");
                if !file.trim().is_empty() {
                    let path = self.tool_path(&file);
                    let Some(source) = self.text_now(tree, &path) else {
                        return self.tool_fail(&call, format!("{file}: no such file."));
                    };
                    let ext = crate::language::file_ext(&path).unwrap_or_default();
                    let markers = self
                        .run_markers
                        .iter()
                        .find(|(exts, _)| exts.contains(&ext.as_str()))
                        .map(|(_, m)| m.markers(&path, &source))
                        .unwrap_or_default();
                    out.push_str(&format!("\nRun points in {}:\n", self.rel(&path)));
                    if markers.is_empty() {
                        out.push_str("  (none)\n");
                    }
                    for m in markers {
                        out.push_str(&format!("- line {}: {}\n", m.line + 1, m.name));
                    }
                }
                self.answer_tool(&call, text(out, false));
            }
            "execute_run_configuration" | "execute_terminal_command" => {
                if call.name == "execute_terminal_command" && s("command").trim().is_empty() {
                    return self.tool_fail(&call, "Say what to run (`command`).");
                }
                if self.settings.bool(BRAVE_KEY) {
                    self.run_confirmed(tree, call);
                } else {
                    self.ask_to_run(tree, call);
                }
            }
            "get_all_open_file_paths" => {
                let active = self.editors.active().map(|d| d.path.clone());
                let mut paths: Vec<PathBuf> = active.iter().cloned().collect();
                for (_, p) in self.all_docs() {
                    if p.is_file() && !paths.contains(&p) {
                        paths.push(p);
                    }
                }
                let list: Vec<String> = paths.iter().map(|p| self.rel(p)).collect();
                let out = json!({
                    "activeFilePath": active.as_deref().map(|p| self.rel(p)),
                    "openFiles": list,
                });
                self.answer_tool(
                    &call,
                    text(
                        serde_json::to_string_pretty(&out).unwrap_or_default(),
                        false,
                    ),
                );
            }
            "open_file_in_editor" => {
                let path = self.tool_path(&s("filePath"));
                if !path.is_file() {
                    return self.tool_fail(&call, format!("{}: no such file.", s("filePath")));
                }
                let at = num(&a, "line").map(|l| {
                    (
                        l.max(1) as u32 - 1,
                        num(&a, "column").unwrap_or(1).max(1) as u32 - 1,
                    )
                });
                self.jump(tree, &path, at);
                self.answer_tool(&call, text(format!("Opened {}", self.rel(&path)), false));
            }
            "list_directory_tree" => {
                let d = s("directoryPath");
                let dir = if d.trim().is_empty() {
                    self.root_dir.clone()
                } else {
                    self.tool_path(&d)
                };
                if !dir.is_dir() {
                    return self.tool_fail(&call, format!("{d}: no such folder."));
                }
                let depth = num(&a, "maxDepth").unwrap_or(3).clamp(1, 20) as usize;
                let excluded = self.excluded.clone();
                let tree_text = dir_tree(
                    &dir,
                    &self.root_dir,
                    depth,
                    &|rel| oxide_index::is_excluded(rel, &excluded),
                    3_000,
                );
                self.answer_tool(&call, text(tree_text, false));
            }
            "search_text" | "search_regex" | "search_file" => self.tool_search(tree, call),
            "read_file" => {
                let p = s("file_path");
                let path = self.tool_path(&p);
                let Some(t) = self.text_now(tree, &path) else {
                    return self.tool_fail(&call, format!("{p}: no such file, or it isn't text."));
                };
                let start = num(&a, "start_line").unwrap_or(1).max(1) as usize;
                let max = num(&a, "max_lines").unwrap_or(2000).clamp(1, 20_000) as usize;
                let total = t.lines().count();
                let mut out: String = t
                    .lines()
                    .enumerate()
                    .skip(start - 1)
                    .take(max)
                    .map(|(i, l)| format!("{:>6}\t{l}\n", i + 1))
                    .collect();
                let shown_end = (start - 1 + max).min(total);
                if shown_end < total {
                    out.push_str(&format!(
                        "[lines {start}-{shown_end} of {total}; read on with start_line {}]\n",
                        shown_end + 1
                    ));
                }
                self.answer_tool(&call, text(out, false));
            }
            "create_new_file" => {
                let p = s("pathInProject");
                if p.trim().is_empty() {
                    return self.tool_fail(&call, "Say where (`pathInProject`).");
                }
                let path = self.tool_path(&p);
                if !self.in_project(&path) {
                    return self.tool_fail(&call, "Files can only be created in the project.");
                }
                if path.exists() && a["overwrite"].as_bool() != Some(true) {
                    return self
                        .tool_fail(&call, format!("{p} exists (set overwrite to replace it)."));
                }
                match self.agent_write(tree, &path, &s("text")) {
                    Ok(_) => {
                        self.answer_tool(&call, text(format!("Created {}", self.rel(&path)), false))
                    }
                    Err(e) => self.tool_fail(&call, format!("Can't create {p}: {e}")),
                }
            }
            "replace_text_in_file" => {
                let p = s("pathInProject");
                let path = self.tool_path(&p);
                if !self.in_project(&path) {
                    return self.tool_fail(&call, "Only files in the project can be changed.");
                }
                let Some(now_text) = self.text_now(tree, &path) else {
                    return self.tool_fail(&call, format!("{p}: no such file."));
                };
                let (old, new) = (s("oldText"), s("newText"));
                if old.is_empty() {
                    return self.tool_fail(&call, "Say what to replace (`oldText`).");
                }
                let all = a["replaceAll"].as_bool() != Some(false);
                let case = a["caseSensitive"].as_bool() != Some(false);
                let re = regex::RegexBuilder::new(&regex::escape(&old))
                    .case_insensitive(!case)
                    .build();
                let Ok(re) = re else {
                    return self.tool_fail(&call, "Can't search for that text.");
                };
                let count = if all {
                    re.find_iter(&now_text).count()
                } else {
                    re.find(&now_text).map_or(0, |_| 1)
                };
                if count == 0 {
                    return self.tool_fail(&call, format!("{p} doesn't contain the text."));
                }
                let replaced = if all {
                    re.replace_all(&now_text, regex::NoExpand(&new))
                        .into_owned()
                } else {
                    re.replace(&now_text, regex::NoExpand(&new)).into_owned()
                };
                match self.agent_write(tree, &path, &replaced) {
                    Ok(_) => self.answer_tool(
                        &call,
                        text(
                            format!("Replaced {count} occurrence(s) in {}", self.rel(&path)),
                            false,
                        ),
                    ),
                    Err(e) => self.tool_fail(&call, format!("Can't write {p}: {e}")),
                }
            }
            "apply_patch" => self.tool_apply_patch(tree, &call),
            "get_repositories" => {
                let Some(repo) = &self.git.repo else {
                    return self.answer_tool(
                        &call,
                        text("The project isn't under version control.", false),
                    );
                };
                let root = repo.root().to_path_buf();
                let branch = self
                    .git
                    .branches
                    .current
                    .clone()
                    .unwrap_or_else(|| "detached HEAD".into());
                let tx = self.tool_results.0.clone();
                let wake = self.waker.clone();
                std::thread::spawn(move || {
                    let remotes = oxide_git::cli::git(&root, &["remote", "-v"]).unwrap_or_default();
                    let mut seen = Vec::new();
                    for l in remotes.lines() {
                        let mut w = l.split_whitespace();
                        if let (Some(n), Some(u)) = (w.next(), w.next()) {
                            let r = format!("{n} {u}");
                            if !seen.contains(&r) {
                                seen.push(r);
                            }
                        }
                    }
                    let out = json!([{
                        "root": root.display().to_string(),
                        "vcs": "Git",
                        "branch": branch,
                        "remotes": seen,
                    }]);
                    let _ = tx.send((
                        call,
                        text(
                            serde_json::to_string_pretty(&out).unwrap_or_default(),
                            false,
                        ),
                    ));
                    if let Some(w) = wake {
                        w.wake();
                    }
                });
            }
            "git_status" => {
                if self.git.repo.is_none() {
                    return self.answer_tool(
                        &call,
                        text("The project isn't under version control.", false),
                    );
                }
                let mut files: Vec<(&PathBuf, &oxide_git::StatusKind)> =
                    self.git.status.iter().collect();
                files.sort();
                let branch = self
                    .git
                    .branches
                    .current
                    .clone()
                    .unwrap_or_else(|| "detached HEAD".into());
                let mut out = format!("On branch {branch}\n");
                if files.is_empty() {
                    out.push_str("Nothing changed: the working tree is clean.\n");
                }
                for (p, k) in files {
                    let kind = match k {
                        oxide_git::StatusKind::Modified => "modified",
                        oxide_git::StatusKind::Added => "added",
                        oxide_git::StatusKind::Deleted => "deleted",
                        oxide_git::StatusKind::Renamed => "renamed",
                        oxide_git::StatusKind::Untracked => "untracked",
                        oxide_git::StatusKind::Conflicted => "conflicted",
                    };
                    out.push_str(&format!("{kind}: {}\n", self.rel(p)));
                }
                self.answer_tool(&call, text(out, false));
            }
            other => self.tool_fail(&call, format!("No tool {other}.")),
        }
    }

    /// The search tools, on a worker: the project's files (by the index
    /// where it narrows them), open editors' text in place of the disk's.
    fn tool_search(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let a = &call.arguments;
        let q = a["q"].as_str().unwrap_or("").to_string();
        if q.is_empty() {
            return self.tool_fail(&call, "Say what to find (`q`).");
        }
        let Some(files) = self.search.files() else {
            return self.tool_fail(
                &call,
                "The project's files are still being listed: call again in a moment.",
            );
        };
        let paths: Vec<String> = a["paths"]
            .as_array()
            .map(|v| {
                v.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let limit = num(a, "limit").unwrap_or(200).clamp(1, 5_000) as usize;
        let root = self.root_dir.clone();
        let open: std::collections::HashMap<PathBuf, ropey::Rope> = self
            .all_docs()
            .into_iter()
            .filter_map(|(e, p)| {
                Some((
                    p,
                    tree.get_mut_quiet::<EditorView>(e)?.buffer.rope().clone(),
                ))
            })
            .collect();
        let index = self.index.as_ref().map(|i| i.handle());
        let case = a["caseSensitive"].as_bool() != Some(false);
        let regex = call.name == "search_regex";
        let files_only = call.name == "search_file";
        let tx = self.tool_results.0.clone();
        let wake = self.waker.clone();
        let work = move || -> Value {
            let rel = |p: &Path| {
                p.strip_prefix(&root)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/")
            };
            if files_only {
                let by_glob = glob(&q);
                let needle = q.to_lowercase();
                let mut found: Vec<String> = files
                    .iter()
                    .map(|p| rel(p))
                    .filter(|r| path_allowed(r, &paths))
                    .filter(|r| {
                        by_glob.as_ref().is_some_and(|g| g.is_match(r))
                            || (!q.contains(['*', '?', '{'])
                                && r.to_lowercase()
                                    .rsplit('/')
                                    .next()
                                    .is_some_and(|n| n.contains(&needle)))
                    })
                    .collect();
                found.sort();
                let more = found.len() > limit;
                found.truncate(limit);
                let mut out = found.join("\n");
                if found.is_empty() {
                    out = "No file matches.".into();
                } else if more {
                    out.push_str(&format!("\n[more than {limit}; narrow the search]"));
                }
                return text(out, false);
            }
            let pattern = if regex { q.clone() } else { regex::escape(&q) };
            let Ok(re) = regex::RegexBuilder::new(&pattern)
                .case_insensitive(!case)
                .build()
            else {
                return text(format!("Not a valid regular expression: {q}"), true);
            };
            // The index narrows which files can match.
            let plan = oxide_index::plan(&q, regex, case);
            let candidates: Option<Vec<PathBuf>> =
                index.as_ref().and_then(|h| h.candidates(&plan)).flatten();
            let mut list: Vec<PathBuf> = match candidates {
                Some(c) => {
                    let mut v: Vec<PathBuf> = c
                        .into_iter()
                        .map(|p| if p.is_absolute() { p } else { root.join(p) })
                        .collect();
                    for p in open.keys() {
                        if !v.contains(p) && files.contains(p) {
                            v.push(p.clone());
                        }
                    }
                    v
                }
                None => files.clone(),
            };
            list.sort();
            list.retain(|p| path_allowed(&rel(p), &paths));
            let mut hits = Vec::new();
            'files: for p in &list {
                let t = match open.get(p) {
                    Some(r) => r.to_string(),
                    None => match std::fs::metadata(p) {
                        Ok(m) if m.len() <= oxide_index::MAX_FILE => {
                            match std::fs::read_to_string(p) {
                                Ok(t) => t,
                                Err(_) => continue,
                            }
                        }
                        _ => continue,
                    },
                };
                for (n, line) in t.lines().enumerate() {
                    for m in re.find_iter(line).filter(|m| !m.is_empty()) {
                        let col = line[..m.start()].chars().count() + 1;
                        let shown: String = if line.len() > 300 {
                            line.chars().take(300).collect()
                        } else {
                            line.to_string()
                        };
                        hits.push(format!(
                            "{}:{}:{}: {}",
                            rel(p),
                            n + 1,
                            col,
                            shown.trim_end()
                        ));
                        if hits.len() >= limit {
                            hits.push(format!("[stopped at {limit} matches; narrow the search]"));
                            break 'files;
                        }
                    }
                }
            }
            if hits.is_empty() {
                text("No matches.", false)
            } else {
                text(hits.join("\n"), false)
            }
        };
        std::thread::spawn(move || {
            let v = work();
            let _ = tx.send((call, v));
            if let Some(w) = wake {
                w.wake();
            }
        });
    }

    /// `apply_patch`: every file's hunks applied to its text as it is now
    /// (all or nothing), then written as an agent's edit.
    fn tool_apply_patch(&mut self, tree: &mut WidgetTree, call: &ToolCall) {
        let patch = call.arguments["patch"].as_str().unwrap_or("");
        let files = match parse_patch(patch) {
            Ok(f) => f,
            Err(e) => return self.tool_fail(call, format!("Can't read the patch: {e}")),
        };
        let mut writes: Vec<(PathBuf, Option<String>)> = Vec::new();
        for f in &files {
            let target = f
                .new
                .as_ref()
                .or(f.old.as_ref())
                .cloned()
                .unwrap_or_default();
            let path = self.tool_path(&target);
            if !self.in_project(&path) {
                return self.tool_fail(call, format!("{target} isn't in the project."));
            }
            if f.new.is_none() {
                writes.push((path, None));
                continue;
            }
            let current = match &f.old {
                None => String::new(),
                Some(o) => match self.text_now(tree, &self.tool_path(o)) {
                    Some(t) => t,
                    None => return self.tool_fail(call, format!("{o}: no such file.")),
                },
            };
            match apply_hunks(&current, &f.hunks) {
                Ok(t) => writes.push((path, Some(t))),
                Err(e) => {
                    return self.tool_fail(call, format!("{target}: {e}. Nothing was changed."));
                }
            }
        }
        let mut done = Vec::new();
        for (path, t) in writes {
            match t {
                Some(t) => {
                    if let Err(e) = self.agent_write(tree, &path, &t) {
                        return self
                            .tool_fail(call, format!("Can't write {}: {e}", self.rel(&path)));
                    }
                    done.push(format!("M {}", self.rel(&path)));
                }
                None => {
                    if let Some(old) = self.text_now(tree, &path) {
                        self.history.record(&path, &old, "Before an agent's edit");
                    }
                    self.delete_path(tree, &path);
                    done.push(format!("D {}", self.rel(&path)));
                }
            }
        }
        self.answer_tool(call, text(format!("Applied:\n{}", done.join("\n")), false));
    }

    /// Ask before an agent runs something (IntelliJ's confirmation; brave
    /// mode skips it).
    fn ask_to_run(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let a = &call.arguments;
        let what = if call.name == "execute_terminal_command" {
            format!("$ {}", a["command"].as_str().unwrap_or(""))
        } else {
            match a["configurationName"].as_str() {
                Some(n) if !n.is_empty() => format!("Run configuration \u{2018}{n}\u{2019}"),
                _ => format!(
                    "The run point at {}:{}",
                    a["filePath"].as_str().unwrap_or("?"),
                    num(a, "line").unwrap_or(0)
                ),
            }
        };
        let who = match call.from {
            crate::agent_tools::Caller::Agent(_) => "An agent",
            crate::agent_tools::Caller::Remote(_) => "An MCP client",
        };
        let brave: std::rc::Rc<std::cell::Cell<bool>> = std::rc::Rc::default();
        let b = brave.clone();
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            let row = tree.add_child(
                body,
                oxide_ui::kit::widgets::Panel::new(oxide_ui::kit::taffy::Style {
                    padding: oxide_ui::kit::taffy::Rect {
                        left: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        right: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        top: oxide_ui::kit::taffy::LengthPercentage::length(10.0),
                        bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                    },
                    ..Default::default()
                }),
            );
            tree.add_child(
                row,
                oxide_ui::kit::widgets::Toggle::new(
                    "Don't ask again (brave mode: run without asking)",
                    false,
                )
                .on_change(move |_, on| b.set(on)),
            );
        });
        let first = format!("{who} wants to run:");
        let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show_with(
            tree,
            "Run on the Agent's Behalf?",
            &[&first, &what],
            Some(content),
            &["Run", "Cancel"],
            0,
            1,
        );
        self.tool_waits.push(Wait::Confirm {
            call,
            overlay,
            choice,
            brave,
        });
    }

    /// Run what was asked (confirmed, or in brave mode).
    fn run_confirmed(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let a = call.arguments.clone();
        let lines = num(&a, "maxLinesCount").unwrap_or(1000).clamp(1, 100_000) as usize;
        let limit = Duration::from_millis(
            num(&a, "timeout")
                .unwrap_or(120_000)
                .clamp(1_000, 3_600_000),
        );
        let now = Instant::now();
        if call.name == "execute_terminal_command" {
            self.tool_tag += 1;
            let tag = self.tool_tag;
            let command = a["command"].as_str().unwrap_or("").to_string();
            let action = oxide_ui::kit::Action(format!("toolwindow.{}", "terminal").into());
            self.show_tool_window(tree, &action, false);
            self.terminal
                .run_command(tag, &command, self.root_dir.clone());
            self.tool_waits.push(Wait::Terminal {
                call,
                tag,
                since: now,
                limit,
                lines,
                mode: a["truncateMode"].as_str().unwrap_or("START").to_string(),
            });
            return;
        }
        // A run point: its configuration (made temporary, as a ▶'s).
        let mut name = a["configurationName"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            let file = a["filePath"].as_str().unwrap_or("");
            let Some(line) = num(&a, "line") else {
                return self.tool_fail(&call, "Say which configuration (`configurationName`), or a run point (`filePath` and `line`).");
            };
            let path = self.tool_path(file);
            let Some(source) = self.text_now(tree, &path) else {
                return self.tool_fail(&call, format!("{file}: no such file."));
            };
            let ext = crate::language::file_ext(&path).unwrap_or_default();
            let markers = self
                .run_markers
                .iter()
                .find(|(exts, _)| exts.contains(&ext.as_str()))
                .map(|(_, m)| m.markers(&path, &source))
                .unwrap_or_default();
            let Some(m) = markers.iter().find(|m| m.line + 1 == line as usize) else {
                let lines: Vec<String> = markers.iter().map(|m| (m.line + 1).to_string()).collect();
                return self.tool_fail(
                    &call,
                    if lines.is_empty() {
                        format!("{file} has no run points.")
                    } else {
                        format!(
                            "No run point on line {line}; there are on lines {}.",
                            lines.join(", ")
                        )
                    },
                );
            };
            name = self.marker_configuration(m);
        }
        let Some(config) = self.run_configs.get(&name).cloned() else {
            let names: Vec<String> = self
                .run_configs
                .list
                .iter()
                .map(|c| c.name.clone())
                .collect();
            return self.tool_fail(
                &call,
                format!(
                    "No configuration \u{2018}{name}\u{2019}. There are: {}.",
                    names.join(", ")
                ),
            );
        };
        let overrides = a["programArguments"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
            || a["envs"].as_object().is_some_and(|e| !e.is_empty())
            || a["workingDirectory"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty());
        if overrides {
            // This run only: the command with the changes, started as
            // the configuration (its steps before launch aren't run).
            let mut cmd = match self.run_configs.command(&self.root_dir, &config) {
                Ok(c) => c,
                Err(e) => return self.tool_fail(&call, format!("Can't run {name}: {e}")),
            };
            if let Some(extra) = a["programArguments"].as_str() {
                cmd.args.extend(split_args(extra));
            }
            if let Some(env) = a["envs"].as_object() {
                for (k, v) in env {
                    cmd.env.retain(|(n, _)| n != k);
                    cmd.env
                        .push((k.clone(), v.as_str().unwrap_or("").to_string()));
                }
            }
            if let Some(d) = a["workingDirectory"]
                .as_str()
                .filter(|d| !d.trim().is_empty())
            {
                cmd.cwd = self.tool_path(d);
            }
            self.run
                .start_with(cmd, None, crate::run::StartOptions::default());
        } else {
            self.run_configuration(&name);
        }
        self.tool_waits.push(Wait::Run {
            call,
            name,
            started: false,
            since: now,
            limit,
            lines,
        });
    }

    /// Calls answered by workers, the network server's calls, and the
    /// waits moved on: each frame and wake while there are any.
    pub(crate) fn run_tool_waits(&mut self, tree: &mut WidgetTree) {
        while let Ok((call, v)) = self.tool_results.1.try_recv() {
            self.answer_tool(&call, v);
        }
        self.take_remote_calls(tree);
        if self.tool_waits.is_empty() {
            if !self.tool_docs.is_empty() {
                self.close_idle_tool_docs(tree);
            }
            return;
        }
        let waits = std::mem::take(&mut self.tool_waits);
        let mut keep = Vec::new();
        for w in waits {
            if let Some(w) = self.step_wait(tree, w) {
                keep.push(w);
            }
        }
        // Calls started meanwhile (a confirmed run) go after.
        keep.append(&mut self.tool_waits);
        self.tool_waits = keep;
        if !self.tool_waits.is_empty() {
            tree.invalidate_at(
                oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                Instant::now() + Duration::from_millis(200),
            );
        }
    }

    /// The network server's calls (D-693), as tool calls of a client.
    fn take_remote_calls(&mut self, tree: &mut WidgetTree) {
        let calls: Vec<crate::mcp_server::RemoteCall> = match &self.remote {
            Some(r) => r.calls.try_iter().collect(),
            None => return,
        };
        for c in calls {
            self.remote_replies.borrow_mut().insert(c.id, c.reply);
            let call = ToolCall {
                from: crate::agent_tools::Caller::Remote(c.id),
                id: json!(c.id),
                name: c.name,
                arguments: c.arguments,
            };
            self.run_agent_tool(tree, call);
        }
    }

    /// One wait moved on: `None` once answered.
    fn step_wait(&mut self, tree: &mut WidgetTree, w: Wait) -> Option<Wait> {
        match w {
            Wait::Problems {
                call,
                files,
                min,
                mut stage,
                since,
                limit,
            } => {
                let waited = since.elapsed();
                let ready = files
                    .iter()
                    .all(|(_, e)| match self.analysis.diagnostics_ready(*e) {
                        Some(r) => r && self.analysis.settled(*e) && !self.analysis.server_busy(*e),
                        None => waited >= OPEN_WAIT,
                    });
                let late = waited >= limit;
                // The servers told the files are saved, so one that checks
                // on saving (a build's warnings) checks them; then, once
                // it has been idle a moment, the problems asked for again
                // (the commit checks' Analyze code, D-652).
                if stage == ProblemStage::Opening && ready {
                    for (_, e) in &files {
                        self.analysis.notify_saved(*e);
                    }
                    stage = ProblemStage::Checking(Instant::now(), None);
                }
                if let ProblemStage::Checking(saved, idle) = stage {
                    let busy = files.iter().any(|(_, e)| self.analysis.server_busy(*e));
                    let idle = if busy {
                        None
                    } else {
                        Some(idle.unwrap_or_else(Instant::now))
                    };
                    let quiet = saved.elapsed() >= Duration::from_millis(1500)
                        && idle.is_some_and(|t| t.elapsed() >= Duration::from_secs(1));
                    if quiet || late {
                        for (_, e) in &files {
                            self.analysis.repull_diagnostics(*e);
                        }
                        stage = ProblemStage::Pulled;
                    } else {
                        stage = ProblemStage::Checking(saved, idle);
                    }
                    return Some(Wait::Problems {
                        call,
                        files,
                        min,
                        stage,
                        since,
                        limit,
                    });
                }
                if !(stage == ProblemStage::Pulled && ready) && !late {
                    return Some(Wait::Problems {
                        call,
                        files,
                        min,
                        stage,
                        since,
                        limit,
                    });
                }
                let mut out = Vec::new();
                for (path, e) in &files {
                    let text_now = tree
                        .get_mut_quiet::<EditorView>(*e)
                        .map(|v| v.buffer.text())
                        .unwrap_or_default();
                    let lines: Vec<&str> = text_now.lines().collect();
                    let mut all: Vec<oxide_lsp::Diagnostic> =
                        self.analysis.diagnostics_of(*e).to_vec();
                    for d in self.analysis.checked_of(path) {
                        if !all
                            .iter()
                            .any(|x| x.range == d.range && x.message == d.message)
                        {
                            all.push(d.clone());
                        }
                    }
                    all.retain(|d| rank(d.severity) <= rank(min));
                    all.sort_by_key(|d| {
                        (
                            rank(d.severity),
                            d.range.start.line,
                            d.range.start.character,
                        )
                    });
                    let served = self.analysis.server_of(*e).is_some();
                    let problems: Vec<Value> = all
                        .iter()
                        .map(|d| {
                            let l = d.range.start.line as usize;
                            json!({
                                "severity": severity_name(d.severity),
                                "description": d.message,
                                "code": d.code,
                                "source": d.source,
                                "line": l + 1,
                                "column": d.range.start.character + 1,
                                "lineContent": lines.get(l).map(|t| t.trim()),
                            })
                        })
                        .collect();
                    let mut entry = json!({ "filePath": self.rel(path), "problems": problems });
                    if !served {
                        entry["note"] = json!("No language server analyses this kind of file.");
                    }
                    out.push(entry);
                }
                let mut v = if out.len() == 1 && call.name == "get_file_problems" {
                    out.remove(0)
                } else {
                    json!(out)
                };
                if late {
                    v = json!({ "result": v, "note": "The analysis hadn't finished in time: these are the problems found so far." });
                }
                self.answer_tool(
                    &call,
                    text(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                );
                None
            }
            Wait::Build {
                call,
                tag,
                since,
                limit,
            } => {
                if let Some(i) = self
                    .tool_builds
                    .iter()
                    .position(|f| f.purpose == crate::builds::Purpose::Tool(tag))
                {
                    let f = self.tool_builds.remove(i);
                    let msgs: Vec<Value> = f
                        .messages
                        .iter()
                        .map(|m| {
                            json!({
                                "severity": match m.severity {
                                    crate::builds::Severity::Error => "error",
                                    crate::builds::Severity::Warning => "warning",
                                    crate::builds::Severity::Info => "info",
                                },
                                "message": m.title,
                                "file": m.file.as_deref().map(|p| self.rel(p)),
                                "line": m.file.as_ref().map(|_| m.line + 1),
                                "column": m.file.as_ref().map(|_| m.col + 1),
                            })
                        })
                        .collect();
                    let errors = f
                        .messages
                        .iter()
                        .filter(|m| m.severity == crate::builds::Severity::Error)
                        .count();
                    let v = json!({
                        "isSuccess": f.ok,
                        "errors": errors,
                        "messages": msgs,
                    });
                    self.answer_tool(
                        &call,
                        text(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                    );
                    return None;
                }
                if since.elapsed() >= limit {
                    self.tool_fail(
                        &call,
                        "The build is still going after the time allowed; see the Build window.",
                    );
                    return None;
                }
                Some(Wait::Build {
                    call,
                    tag,
                    since,
                    limit,
                })
            }
            Wait::Run {
                call,
                name,
                mut started,
                since,
                limit,
                lines,
            } => {
                started |= !self.run.is_pending(&name) && self.run.exit_code(&name).is_none();
                let ended = started && self.run.exit_code(&name).is_some();
                let late = since.elapsed() >= limit;
                if !ended && !late {
                    return Some(Wait::Run {
                        call,
                        name,
                        started,
                        since,
                        limit,
                        lines,
                    });
                }
                let output = self.run.output_of(tree, &name).unwrap_or_default();
                let output = truncate_lines(&output, lines, "START");
                let v = match self.run.exit_code(&name) {
                    Some(code) if ended => json!({
                        "configuration": name,
                        "exitCode": code,
                        "stopped": code.is_none(),
                        "output": output,
                    }),
                    _ => json!({
                        "configuration": name,
                        "timedOut": true,
                        "note": "It's still running (see the Run window); the output so far.",
                        "output": output,
                    }),
                };
                self.answer_tool(
                    &call,
                    text(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                );
                None
            }
            Wait::Terminal {
                call,
                tag,
                since,
                limit,
                lines,
                mode,
            } => {
                let state = self.terminal.command_state(tree, tag);
                let late = since.elapsed() >= limit;
                match state {
                    Some((true, code, out)) => {
                        let v = json!({
                            "command_exit_code": code,
                            "command_output": truncate_lines(&out, lines, &mode),
                        });
                        self.answer_tool(
                            &call,
                            text(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                        );
                        None
                    }
                    Some((false, _, out)) if late => {
                        let v = json!({
                            "timedOut": true,
                            "note": "It's still running in the Terminal; the output so far.",
                            "command_output": truncate_lines(&out, lines, &mode),
                        });
                        self.answer_tool(
                            &call,
                            text(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                        );
                        None
                    }
                    None if late
                        || (!self.terminal.command_pending(tag)
                            && since.elapsed() >= Duration::from_secs(10)) =>
                    {
                        self.tool_fail(&call, "The command couldn't be started in the Terminal.");
                        None
                    }
                    _ => Some(Wait::Terminal {
                        call,
                        tag,
                        since,
                        limit,
                        lines,
                        mode,
                    }),
                }
            }
            Wait::Confirm {
                call,
                overlay,
                choice,
                brave,
            } => match choice.get() {
                None if tree.is_overlay(overlay) => Some(Wait::Confirm {
                    call,
                    overlay,
                    choice,
                    brave,
                }),
                Some(0) => {
                    tree.close_overlay(overlay);
                    if brave.get() {
                        self.settings.set(
                            BRAVE_KEY,
                            Some(Value::Bool(true)),
                            crate::settings::Scope::Global,
                        );
                        self.save_settings();
                    }
                    self.run_confirmed(tree, call);
                    None
                }
                _ => {
                    tree.close_overlay(overlay);
                    self.tool_fail(&call, "The user didn't allow it to run.");
                    None
                }
            },
            Wait::Format {
                call,
                editor,
                path,
                before,
                mut started,
                reformat,
                since,
            } => {
                if !started {
                    let ready = match self.analysis.diagnostics_ready(editor) {
                        Some(_) => self.analysis.settled(editor),
                        None => since.elapsed() >= OPEN_WAIT,
                    };
                    if !ready && since.elapsed() < SERVER_WAIT {
                        return Some(Wait::Format {
                            call,
                            editor,
                            path,
                            before,
                            started,
                            reformat,
                            since,
                        });
                    }
                    if self.format_run.is_some() {
                        return Some(Wait::Format {
                            call,
                            editor,
                            path,
                            before,
                            started,
                            reformat,
                            since,
                        });
                    }
                    self.start_format_run(
                        tree,
                        vec![editor],
                        crate::FormatRun::saving(reformat, !reformat),
                    );
                    started = true;
                    return Some(Wait::Format {
                        call,
                        editor,
                        path,
                        before,
                        started,
                        reformat,
                        since,
                    });
                }
                if self.format_run.is_some() && since.elapsed() < SERVER_WAIT * 2 {
                    return Some(Wait::Format {
                        call,
                        editor,
                        path,
                        before,
                        started,
                        reformat,
                        since,
                    });
                }
                let after = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .map(|e| e.buffer.text())
                    .unwrap_or_default();
                let what = if reformat {
                    "Reformatted"
                } else {
                    "Optimized the imports of"
                };
                let msg = if after == before {
                    if self.analysis.server_of(editor).is_none() {
                        format!("{}: no formatter for this kind of file.", self.rel(&path))
                    } else if reformat {
                        format!("{} is already formatted.", self.rel(&path))
                    } else {
                        format!("{}'s imports are already optimized.", self.rel(&path))
                    }
                } else {
                    format!("{what} {} (saved).", self.rel(&path))
                };
                self.answer_tool(&call, text(msg, false));
                None
            }
            Wait::Symbols {
                call,
                query,
                limit,
                starting,
                mut asked,
                mut got,
                since,
            } => {
                let late = since.elapsed() >= SERVER_WAIT;
                if asked.is_empty() {
                    let running = self.analysis.running_servers();
                    let ready = running.iter().any(|s| self.analysis.server_quiet(*s));
                    if (running.is_empty() || !ready) && !late {
                        return Some(Wait::Symbols {
                            call,
                            query,
                            limit,
                            starting,
                            asked,
                            got,
                            since,
                        });
                    }
                    for s in running {
                        if let Some(id) =
                            self.analysis
                                .ask(s, "workspace/symbol", json!({ "query": query }))
                        {
                            asked.push((s, id));
                        }
                    }
                    if asked.is_empty() {
                        self.tool_fail(&call, "No language server is running for this project.");
                        return None;
                    }
                    return Some(Wait::Symbols {
                        call,
                        query,
                        limit,
                        starting,
                        asked,
                        got,
                        since,
                    });
                }
                let mine: Vec<_> = self
                    .analysis
                    .answers
                    .extract_if(.., |(s, id, _)| asked.contains(&(*s, *id)))
                    .collect();
                for (s, id, v) in mine {
                    asked.retain(|x| *x != (s, id));
                    if let Some(Value::Array(a)) = v {
                        got.extend(a);
                    }
                }
                if !asked.is_empty() && !late {
                    // An empty `asked` vector means "ask"; keep a marker.
                    return Some(Wait::Symbols {
                        call,
                        query,
                        limit,
                        starting,
                        asked,
                        got,
                        since,
                    });
                }
                self.analysis.forget(&asked);
                let root = self.root_dir.clone();
                let q = query.to_lowercase();
                got.sort_by_key(|s| {
                    let n = s["name"].as_str().unwrap_or("").to_lowercase();
                    (n != q, !n.starts_with(&q), n.len())
                });
                let lines: Vec<String> = got
                    .iter()
                    .take(limit)
                    .map(|s| {
                        let loc = &s["location"];
                        let place_s = if loc["range"].is_object() {
                            place(&root, loc["uri"].as_str().unwrap_or(""), &loc["range"])
                        } else {
                            let uri = loc["uri"].as_str().unwrap_or("");
                            let p = oxide_lsp::uri_to_path(uri).unwrap_or_default();
                            p.strip_prefix(&root).unwrap_or(&p).display().to_string()
                        };
                        let container = s["containerName"].as_str().filter(|c| !c.is_empty());
                        format!(
                            "{} {}{} at {place_s}",
                            symbol_kind(s["kind"].as_u64().unwrap_or(0)),
                            s["name"].as_str().unwrap_or("?"),
                            container.map_or(String::new(), |c| format!(" (in {c})")),
                        )
                    })
                    .collect();
                let mut out = if lines.is_empty() {
                    format!("No symbol matches {query}.")
                } else {
                    lines.join("\n")
                };
                if got.len() > limit {
                    out.push_str(&format!(
                        "\n[{} more; narrow the search]",
                        got.len() - limit
                    ));
                }
                self.answer_tool(&call, text(out, false));
                None
            }
            Wait::Lsp {
                call,
                editor,
                path,
                job,
                asked,
                got,
                since,
            } => self.step_lsp(tree, call, editor, path, job, asked, got, since),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_lsp(
        &mut self,
        tree: &mut WidgetTree,
        call: ToolCall,
        editor: WidgetId,
        path: PathBuf,
        mut job: LspJob,
        mut asked: Vec<(usize, oxide_lsp::RequestId)>,
        mut got: Vec<Option<Value>>,
        since: Instant,
    ) -> Option<Wait> {
        let late = since.elapsed() >= SERVER_WAIT;
        let keep = |job, asked, got| {
            Some(Wait::Lsp {
                call: call.clone(),
                editor,
                path: path.clone(),
                job,
                asked,
                got,
                since,
            })
        };
        let (Some(server), Some(uri)) = (
            self.analysis.server_of(editor),
            self.analysis.uri_of(editor),
        ) else {
            if since.elapsed() >= OPEN_WAIT * 4 {
                self.tool_fail(
                    &call,
                    format!("No language server serves {}.", self.rel(&path)),
                );
                return None;
            }
            return keep(job, asked, got);
        };
        // Nothing asked yet: once the server has settled, the first ask.
        if asked.is_empty() && got.is_empty() {
            if !self.analysis.settled(editor) && !late {
                return keep(job, asked, got);
            }
            let doc = json!({ "uri": uri });
            let pos = |at: (u32, u32)| json!({ "line": at.0, "character": at.1 });
            match &job {
                LspJob::Info { at } => {
                    let p = json!({ "textDocument": doc, "position": pos(*at) });
                    for m in ["textDocument/hover", "textDocument/definition"] {
                        if let Some(id) = self.analysis.ask(server, m, p.clone()) {
                            asked.push((server, id));
                        }
                    }
                }
                LspJob::Rename { .. } => {
                    if let Some(id) = self.analysis.ask(
                        server,
                        "textDocument/documentSymbol",
                        json!({ "textDocument": doc }),
                    ) {
                        asked.push((server, id));
                    }
                }
                LspJob::Calls { at, .. } => {
                    let p = json!({ "textDocument": doc, "position": pos(*at) });
                    if let Some(id) =
                        self.analysis
                            .ask(server, "textDocument/prepareCallHierarchy", p)
                    {
                        asked.push((server, id));
                    }
                }
            }
            if asked.is_empty() {
                self.tool_fail(&call, "The language server isn't running.");
                return None;
            }
            return keep(job, asked, got);
        }
        // Answers, in the order asked.
        let mine: Vec<_> = self
            .analysis
            .answers
            .extract_if(.., |(s, id, _)| asked.contains(&(*s, *id)))
            .collect();
        let mut answered: Vec<((usize, oxide_lsp::RequestId), Option<Value>)> = Vec::new();
        for (s, id, v) in mine {
            answered.push(((s, id), v));
        }
        if answered.is_empty() && !late {
            return keep(job, asked, got);
        }
        let order = asked.clone();
        let mut results: Vec<Option<Value>> = Vec::new();
        for k in &order {
            match answered.iter().position(|(a, _)| a == k) {
                Some(i) => results.push(answered.remove(i).1),
                None if late => results.push(None),
                None => {
                    // Not all in yet: put back what came.
                    for (k, v) in answered {
                        self.analysis.answers.push((k.0, k.1, v));
                    }
                    return keep(job, asked, got);
                }
            }
        }
        if late {
            self.analysis.forget(&asked);
        }
        asked.clear();
        got.extend(results.iter().cloned());
        let root = self.root_dir.clone();
        match &mut job {
            LspJob::Info { .. } => {
                let hover = results.first().cloned().flatten();
                let def = results.get(1).cloned().flatten();
                let mut out = String::new();
                if let Some(h) = &hover {
                    out.push_str(&hover_text(h));
                }
                let locs: Vec<Value> = match &def {
                    Some(Value::Array(a)) => a.clone(),
                    Some(v @ Value::Object(_)) => vec![v.clone()],
                    _ => Vec::new(),
                };
                for l in locs {
                    let (uri, range) = if l["targetUri"].is_string() {
                        (
                            l["targetUri"].as_str().unwrap_or(""),
                            &l["targetSelectionRange"],
                        )
                    } else {
                        (l["uri"].as_str().unwrap_or(""), &l["range"])
                    };
                    out.push_str(&format!("\n\nDeclared at {}", place(&root, uri, range)));
                    // The declaration's line, for context.
                    if let Some(p) = oxide_lsp::uri_to_path(uri)
                        && let Some(t) = self.text_now(tree, &p)
                        && let Some(line) = t
                            .lines()
                            .nth(range["start"]["line"].as_u64().unwrap_or(0) as usize)
                    {
                        out.push_str(&format!(":\n```\n{}\n```", line.trim()));
                    }
                }
                if out.trim().is_empty() {
                    out = "Nothing is known about the symbol there (no documentation or declaration).".into();
                }
                self.answer_tool(&call, text(out.trim(), false));
                None
            }
            LspJob::Rename {
                name,
                line,
                new_name,
                renaming,
            } => {
                if !*renaming {
                    // Where the name is: a declared symbol, else a use.
                    let text = self.text_now(tree, &path).unwrap_or_default();
                    let at = results
                        .first()
                        .cloned()
                        .flatten()
                        .and_then(|v| find_symbol(&v, name, line.map(|l| l as u32)))
                        // A flat answer gives the item's range: its name
                        // is the first one in it.
                        .and_then(|(l, _)| {
                            let (l, c) = (l as usize..l as usize + 200)
                                .find_map(|n| find_word(&text, name, Some(n)))?;
                            Self::lsp_position(tree, editor, l as u64 + 1, c as u64 + 1)
                        })
                        .or_else(|| {
                            let t = self.text_now(tree, &path)?;
                            let (l, c) =
                                find_word(&t, name, *line).or_else(|| find_word(&t, name, None))?;
                            Self::lsp_position(tree, editor, l as u64 + 1, c as u64 + 1)
                        });
                    let Some(at) = at else {
                        self.tool_fail(&call, format!("{name} isn't in {}.", self.rel(&path)));
                        return None;
                    };
                    let p = json!({
                        "textDocument": { "uri": uri },
                        "position": { "line": at.0, "character": at.1 },
                        "newName": new_name,
                    });
                    match self.analysis.ask(server, "textDocument/rename", p) {
                        Some(id) => asked.push((server, id)),
                        None => {
                            self.tool_fail(&call, "The language server isn't running.");
                            return None;
                        }
                    }
                    *renaming = true;
                    return keep(job, asked, got);
                }
                let Some(edit) = results.first().cloned().flatten() else {
                    let why = order
                        .iter()
                        .find_map(|k| {
                            self.analysis
                                .answer_errors
                                .iter()
                                .find(|(x, _)| x == k)
                                .map(|(_, m)| m.clone())
                        })
                        .unwrap_or_else(|| "it didn't answer".into());
                    self.tool_fail(
                        &call,
                        format!("The language server couldn't rename {name} to {new_name}: {why}"),
                    );
                    return None;
                };
                let edit = oxide_lsp::workspace_edit(&edit);
                if edit.changes.is_empty() {
                    self.tool_fail(
                        &call,
                        format!("Nothing to rename: {name} has no references the server knows."),
                    );
                    return None;
                }
                let open: Vec<(PathBuf, WidgetId)> = self
                    .all_docs()
                    .into_iter()
                    .chain(self.tool_doc_list())
                    .map(|(e, p)| (p, e))
                    .collect();
                let open_editor = |p: &Path| open.iter().find(|(q, _)| q == p).map(|(_, e)| *e);
                match crate::workspace_edit::apply(
                    tree,
                    &self.analysis,
                    &self.root_dir,
                    &open_editor,
                    &edit,
                ) {
                    Ok((files, editors)) => {
                        for e in editors {
                            self.save_editor(tree, e);
                        }
                        let names: Vec<String> = edit
                            .changes
                            .iter()
                            .filter_map(|c| match c {
                                oxide_lsp::FileChange::Edit { uri, .. }
                                | oxide_lsp::FileChange::Create { uri, .. } => {
                                    oxide_lsp::uri_to_path(uri)
                                }
                            })
                            .map(|p| self.rel(&p))
                            .collect();
                        self.answer_tool(
                            &call,
                            text(
                                format!(
                                    "Renamed {name} to {new_name} in {files} file(s), saved: {}",
                                    names.join(", ")
                                ),
                                false,
                            ),
                        );
                    }
                    Err(e) => self.tool_fail(&call, format!("Can't rename: {e}")),
                }
                None
            }
            LspJob::Calls {
                callers,
                depth,
                nodes,
                expanding,
                ..
            } => {
                let method = if *callers {
                    "callHierarchy/incomingCalls"
                } else {
                    "callHierarchy/outgoingCalls"
                };
                let key = if *callers { "from" } else { "to" };
                if nodes.is_empty() {
                    // The prepared item(s): the roots.
                    let items = results
                        .first()
                        .cloned()
                        .flatten()
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default();
                    if items.is_empty() {
                        self.tool_fail(&call, "There's no function at that position.");
                        return None;
                    }
                    for it in items {
                        nodes.push(CallNode {
                            item: it,
                            level: 0,
                            children: Vec::new(),
                            done: false,
                        });
                    }
                } else {
                    for (k, r) in results.iter().enumerate() {
                        let Some(&parent) = expanding.get(k) else {
                            continue;
                        };
                        let level = nodes[parent].level + 1;
                        for c in r.as_ref().and_then(|v| v.as_array()).into_iter().flatten() {
                            let item = c[key].clone();
                            let i = nodes.len();
                            nodes.push(CallNode {
                                item,
                                level,
                                children: Vec::new(),
                                done: false,
                            });
                            nodes[parent].children.push(i);
                        }
                    }
                }
                // The next level, unless deep enough (or late).
                let frontier: Vec<usize> = (0..nodes.len())
                    .filter(|&i| !nodes[i].done && nodes[i].level < *depth)
                    .take(60)
                    .collect();
                expanding.clear();
                if !late && !frontier.is_empty() {
                    for i in frontier {
                        nodes[i].done = true;
                        if let Some(id) =
                            self.analysis
                                .ask(server, method, json!({ "item": nodes[i].item }))
                        {
                            asked.push((server, id));
                            expanding.push(i);
                        }
                    }
                    if !asked.is_empty() {
                        return keep(job, asked, got);
                    }
                }
                // The tree, as text.
                let mut out = String::new();
                fn print(nodes: &[CallNode], i: usize, root: &Path, out: &mut String) {
                    let n = &nodes[i];
                    let it = &n.item;
                    let detail = it["detail"].as_str().filter(|d| !d.is_empty());
                    out.push_str(&format!(
                        "{}{} {}{} at {}\n",
                        "  ".repeat(n.level),
                        symbol_kind(it["kind"].as_u64().unwrap_or(12)),
                        it["name"].as_str().unwrap_or("?"),
                        detail.map_or(String::new(), |d| format!(" ({d})")),
                        place(
                            root,
                            it["uri"].as_str().unwrap_or(""),
                            &it["selectionRange"]
                        ),
                    ));
                    for &c in &n.children {
                        print(nodes, c, root, out);
                    }
                }
                let roots: Vec<usize> = (0..nodes.len()).filter(|&i| nodes[i].level == 0).collect();
                out.push_str(if *callers {
                    "Callers (each level calls the one above):\n"
                } else {
                    "Callees (each level is called by the one above):\n"
                });
                for r in roots {
                    print(nodes, r, &root, &mut out);
                }
                if nodes.len() == 1 || nodes.iter().all(|n| n.level == 0) {
                    out.push_str(if *callers {
                        "  (no callers found)\n"
                    } else {
                        "  (no calls found)\n"
                    });
                }
                self.answer_tool(&call, text(out, false));
                None
            }
        }
    }
}

/// Settings ▸ Tools ▸ MCP Server's brave mode: agents' runs aren't asked
/// about.
pub const BRAVE_KEY: &str = "mcp.brave";

/// A command line's arguments (double quotes group words).
fn split_args(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for ch in s.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_paths() {
        assert!(glob("*.rs").unwrap().is_match("src/main.rs"));
        assert!(glob("src/**/*.rs").unwrap().is_match("src/a/b/c.rs"));
        assert!(glob("src/**/*.rs").unwrap().is_match("src/c.rs"));
        assert!(!glob("src/*.rs").unwrap().is_match("src/a/c.rs"));
        assert!(glob("*.{toml,json}").unwrap().is_match("a/Project.toml"));
        assert!(path_allowed(
            "src/a.rs",
            &["src/**".into(), "!**/*.md".into()]
        ));
        assert!(!path_allowed(
            "src/a.md",
            &["src/**".into(), "!**/*.md".into()]
        ));
        assert!(path_allowed("x", &[]));
    }

    #[test]
    fn patches_parse_and_apply() {
        let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n@@ -5,2 +5,3 @@\n five\n six\n+seven\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+n1\n+n2\n--- a/gone.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-g\n";
        let files = parse_patch(patch).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].new.as_deref(), Some("a.txt"));
        assert_eq!(files[1].old, None);
        assert_eq!(files[2].new, None);
        let text = "one\ntwo\nthree\nfour\nfive\nsix\n";
        assert_eq!(
            apply_hunks(text, &files[0].hunks).unwrap(),
            "one\nTWO\nthree\nfour\nfive\nsix\nseven\n"
        );
        // A line added above since: found a line lower.
        let moved = "zero\none\ntwo\nthree\nfour\nfive\nsix\n";
        assert_eq!(
            apply_hunks(moved, &files[0].hunks).unwrap(),
            "zero\none\nTWO\nthree\nfour\nfive\nsix\nseven\n"
        );
        assert_eq!(apply_hunks("", &files[1].hunks).unwrap(), "n1\nn2\n");
        assert!(apply_hunks("nothing alike\n", &files[0].hunks).is_err());
    }

    #[test]
    fn output_is_cut_to_its_last_lines() {
        let t = "1\n2\n3\n4\n5";
        assert_eq!(truncate_lines(t, 2, "START"), "[3 lines left out]\n4\n5");
        assert_eq!(truncate_lines(t, 2, "END"), "1\n2\n[3 lines left out]");
        assert_eq!(truncate_lines(t, 2, "NONE"), t);
        assert_eq!(truncate_lines(t, 9, "START"), t);
    }

    #[test]
    fn symbols_and_words_are_found() {
        let syms = json!([
            { "name": "Outer", "selectionRange": { "start": { "line": 1, "character": 7 } },
              "children": [ { "name": "run", "selectionRange": { "start": { "line": 3, "character": 11 } } } ] },
            { "name": "run", "selectionRange": { "start": { "line": 9, "character": 3 } } },
        ]);
        assert_eq!(find_symbol(&syms, "run", None), Some((3, 11)));
        assert_eq!(find_symbol(&syms, "run", Some(9)), Some((9, 3)));
        assert_eq!(find_symbol(&syms, "nope", None), None);
        assert_eq!(find_word("let xy = x;\nx += 1", "x", None), Some((0, 9)));
        assert_eq!(find_word("let xy = x;\nx += 1", "x", Some(1)), Some((1, 0)));
        assert_eq!(
            hover_text(&json!({ "contents": { "kind": "markdown", "value": "**fn** a" } })),
            "**fn** a"
        );
        assert_eq!(
            hover_text(&json!({ "contents": [{ "language": "rust", "value": "fn a()" }, "Docs"] })),
            "```rust\nfn a()\n```\n\nDocs"
        );
        assert_eq!(symbol_kind(12), "function");
        assert_eq!(split_args("a \"b c\" d"), ["a", "b c", "d"]);
    }

    #[test]
    fn trees_list_folders_first() {
        let dir = std::env::temp_dir().join(format!("oxide-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/deep")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("Project.toml"), "").unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        std::fs::write(dir.join("src/deep/x.rs"), "").unwrap();
        let t = dir_tree(&dir, &dir, 2, &|r| r == "target", 100);
        let lines: Vec<&str> = t.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                "├── src/",
                "│   ├── deep/",
                "│   └── main.rs",
                "└── Project.toml"
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bench(name: &str) -> (WidgetTree, Workbench, PathBuf) {
        let dir = std::env::temp_dir().join(format!("oxide-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(dir.join("src/lib.txt"), "alpha\nbeta\n").unwrap();
        let mut tree = WidgetTree::new();
        let wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        (tree, wb, dir)
    }

    /// A call as the network server makes it, answered within `secs`.
    fn call(
        wb: &mut Workbench,
        tree: &mut WidgetTree,
        name: &str,
        args: Value,
        secs: u64,
    ) -> Option<Value> {
        let (tx, rx) = std::sync::mpsc::channel();
        let n = crate::mcp_server::next_id();
        wb.remote_replies.borrow_mut().insert(n, tx);
        wb.run_agent_tool(
            tree,
            ToolCall {
                from: crate::agent_tools::Caller::Remote(n),
                id: json!(n),
                name: name.into(),
                arguments: args,
            },
        );
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            if let Ok(v) = rx.try_recv() {
                return Some(v);
            }
            if Instant::now() >= until {
                return None;
            }
            wb.run_tool_waits(tree);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn body(v: &Value) -> (String, bool) {
        (
            v["content"][0]["text"].as_str().unwrap_or("").to_string(),
            v["isError"].as_bool().unwrap_or(false),
        )
    }

    /// The file tools on a project: read (numbered), create (in the
    /// project only), replace, patch, the tree and the open files.
    #[test]
    fn file_tools_read_and_change_the_project() {
        let (mut tree, mut wb, dir) = bench("files");
        let (t, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "read_file",
                json!({ "file_path": "a.txt", "start_line": 2 }),
                2,
            )
            .unwrap(),
        );
        assert!(
            !err && t.contains("     2\ttwo\n") && !t.contains("one"),
            "{t}"
        );
        let (t, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "create_new_file",
                json!({ "pathInProject": "src/new.txt", "text": "n\n" }),
                2,
            )
            .unwrap(),
        );
        assert!(!err, "{t}");
        assert_eq!(
            std::fs::read_to_string(dir.join("src/new.txt")).unwrap(),
            "n\n"
        );
        let (_, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "create_new_file",
                json!({ "pathInProject": "src/new.txt", "text": "x" }),
                2,
            )
            .unwrap(),
        );
        assert!(err, "it exists");
        let (_, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "create_new_file",
                json!({ "pathInProject": "../outside.txt", "text": "x" }),
                2,
            )
            .unwrap(),
        );
        assert!(err, "outside the project");
        assert!(!dir.parent().unwrap().join("outside.txt").exists());
        let (t, err) = body(&call(&mut wb, &mut tree, "replace_text_in_file", json!({ "pathInProject": "a.txt", "oldText": "TWO", "newText": "2", "caseSensitive": false }), 2).unwrap());
        assert!(!err, "{t}");
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\n2\nthree\n"
        );
        let patch =
            "--- a/src/lib.txt\n+++ b/src/lib.txt\n@@ -1,2 +1,2 @@\n alpha\n-beta\n+gamma\n";
        let (t, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "apply_patch",
                json!({ "patch": patch }),
                2,
            )
            .unwrap(),
        );
        assert!(!err && t.contains("M src/lib.txt"), "{t}");
        assert_eq!(
            std::fs::read_to_string(dir.join("src/lib.txt")).unwrap(),
            "alpha\ngamma\n"
        );
        let (t, _) = body(&call(&mut wb, &mut tree, "list_directory_tree", json!({}), 2).unwrap());
        assert!(t.contains("├── src/") && t.contains("a.txt"), "{t}");
        let (t, _) = body(
            &call(
                &mut wb,
                &mut tree,
                "open_file_in_editor",
                json!({ "filePath": "a.txt", "line": 2 }),
                2,
            )
            .unwrap(),
        );
        assert!(t.starts_with("Opened a.txt"), "{t}");
        let (t, _) =
            body(&call(&mut wb, &mut tree, "get_all_open_file_paths", json!({}), 2).unwrap());
        assert!(t.contains("\"activeFilePath\": \"a.txt\""), "{t}");
        let (t, _) = body(&call(&mut wb, &mut tree, "git_status", json!({}), 2).unwrap());
        assert!(t.contains("isn't under version control"), "{t}");
        let (t, err) = body(&call(&mut wb, &mut tree, "nope", json!({}), 2).unwrap());
        assert!(err && t.contains("No tool nope"), "{t}");
        // A file no server analyses: its (no) problems, said so.
        let (t, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "get_file_problems",
                json!({ "filePath": "a.txt" }),
                10,
            )
            .unwrap(),
        );
        assert!(
            !err && t.contains("\"problems\": []") && t.contains("No language server"),
            "{t}"
        );
        let (_, err) = body(&call(&mut wb, &mut tree, "build_project", json!({}), 2).unwrap());
        assert!(err, "nothing builds it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Running something asks first; Cancel answers that it wasn't
    /// allowed; brave mode doesn't ask.
    #[test]
    fn runs_are_asked_about_unless_brave() {
        let (mut tree, mut wb, dir) = bench("runs");
        assert!(
            call(
                &mut wb,
                &mut tree,
                "execute_terminal_command",
                json!({ "command": "echo hi" }),
                0
            )
            .is_none()
        );
        let Some(Wait::Confirm { choice, .. }) = wb.tool_waits.last() else {
            panic!("a question");
        };
        choice.set(Some(1));
        wb.run_tool_waits(&mut tree);
        assert!(wb.tool_waits.is_empty());
        // Brave: no question (the Terminal isn't there in a test, so it
        // waits for it).
        wb.settings.set(
            BRAVE_KEY,
            Some(Value::Bool(true)),
            crate::settings::Scope::Global,
        );
        let _ = call(
            &mut wb,
            &mut tree,
            "execute_terminal_command",
            json!({ "command": "echo hi" }),
            0,
        );
        assert!(matches!(wb.tool_waits.last(), Some(Wait::Terminal { .. })));
        let (t, _) =
            body(&call(&mut wb, &mut tree, "get_run_configurations", json!({}), 2).unwrap());
        assert!(t.starts_with("Run configurations:"), "{t}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
