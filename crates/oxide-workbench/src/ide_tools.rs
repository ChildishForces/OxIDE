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
//! read only the project's files (and files an editor shows, D-699) and
//! write only inside it, through no link out of it (D-698). Running or
//! building something asks you first unless Settings ▸ Tools ▸ MCP
//! Server's brave mode is on (D-700), and in Safe Mode waits for the
//! project's trust (D-704).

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
`create_new_file`, `replace_text_in_file` and `apply_patch` read and change the project's files \
(unsaved editor text included; Local History keeps what they were; paths outside the project \
are refused); `get_all_open_file_paths` and \
`open_file_in_editor` show what the user is looking at; `get_repositories` and `git_status` \
give version control's state; `push_branch` pushes a branch, `create_pull_request` creates a pull \
request on GitHub (pushing its branch first) and `list_pull_requests` lists them, with the \
user's GitHub account (the user is asked first). The debugger's tools: `xdebug_add_breakpoint`, \
`xdebug_remove_breakpoint` and `xdebug_list_breakpoints` manage breakpoints; \
`xdebug_start_debug_session` debugs a run configuration and waits for it to stop; \
`xdebug_get_state` gives the stack and variables, `xdebug_evaluate` evaluates an expression in a \
frame, and `xdebug_control` resumes, pauses, steps or stops. Lines and columns are 1-based.";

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
                "newName": { "type": "string", "description": "The name to give it." },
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
                "configurationName": { "type": "string", "description": "The run configuration's name, as get_run_configurations lists it (or give filePath and line instead)." },
                "filePath": file_arg("A file with a run point (with line), instead of a name."),
                "line": int_arg("The run point's 1-based line."),
                "programArguments": { "type": "string", "description": "Arguments added for this run." },
                "envs": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Environment variables for this run." },
                "workingDirectory": { "type": "string", "description": "The folder to run in for this run: one of the project's, absolute or relative to it." },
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
                "command": { "type": "string", "description": "The shell command, as you would type it in the Terminal." },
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
                "q": { "type": "string", "description": "The text to find." },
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
                "paths": { "type": "array", "items": { "type": "string" }, "description": "Globs the files must match (e.g. \"src/**/*.rs\"); `!` before one leaves files out." },
                "caseSensitive": { "type": "boolean", "description": "Default true." },
                "limit": int_arg("At most this many matches (default 200)."),
            }),
            &["q"],
            true,
        ),
        tool(
            "search_file",
            "Find the project's files by a glob on their paths (\"**/*.toml\") or a part of their names.",
            json!({
                "q": { "type": "string", "description": "A glob on the files' paths relative to the project (\"**/*.toml\"), or a part of their names (any case)." },
                "paths": { "type": "array", "items": { "type": "string" }, "description": "Globs the files must match (e.g. \"src/**/*.rs\"); `!` before one leaves files out." },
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
            json!({
                "pathInProject": file(),
                "text": { "type": "string", "description": "The file's text (default: empty)." },
                "overwrite": { "type": "boolean", "description": "Replace the file if it exists (default false: fail)." },
            }),
            &["pathInProject"],
            false,
        ),
        tool(
            "replace_text_in_file",
            "Replace text in a file (open editors take the change; Local History keeps the old text).",
            json!({
                "pathInProject": file(),
                "oldText": { "type": "string", "description": "The text to replace, exactly as it is in the file (line breaks included)." },
                "newText": { "type": "string", "description": "The text to put in its place." },
                "replaceAll": { "type": "boolean", "description": "Every occurrence (default true), else the first." },
                "caseSensitive": { "type": "boolean", "description": "Default true." },
            }),
            &["pathInProject", "oldText", "newText"],
            false,
        ),
        tool(
            "apply_patch",
            "Apply a unified diff (as `git diff` makes, one or more files; new and deleted files too) to the project's files, as they are in the editor.",
            json!({ "patch": { "type": "string", "description": "The diff: `--- a/path` and `+++ b/path` lines (`/dev/null` for a new or deleted file), then its hunks. Paths are relative to the project." } }),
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
    .into_iter()
    .chain(crate::ide_tools_git::tools())
    .chain(crate::ide_tools_debug::tools())
    .collect()
}

/// The tools that ask the user first (D-700, D-1146), unless brave mode
/// is on: they run the project's code or publish.
pub const ASKS_FIRST: &[&str] = &[
    "build_project",
    "execute_run_configuration",
    "execute_terminal_command",
    "xdebug_start_debug_session",
    "push_branch",
    "create_pull_request",
];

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

/// The largest file the tools read from disk (bigger ones are refused, as
/// are pipes and devices, which would never end).
pub const MAX_READ: u64 = 16 * 1024 * 1024;

/// A file on disk the tools may read as text: a regular file (after
/// links) no bigger than [`MAX_READ`].
pub fn readable_file(path: &Path) -> Result<(), String> {
    let m = std::fs::metadata(path).map_err(|_| "no such file".to_string())?;
    if !m.is_file() {
        return Err(if m.is_dir() {
            "it's a folder".into()
        } else {
            "it isn't a regular file (a pipe or a device)".into()
        });
    }
    if m.len() > MAX_READ {
        return Err(format!(
            "it's too big ({} MB; at most {} MB)",
            m.len() / (1024 * 1024),
            MAX_READ / (1024 * 1024)
        ));
    }
    Ok(())
}

/// Where an agent may read `path` (D-699, the user's): in the project
/// (after links), or a file the IDE already shows in an editor (a
/// library's source opened by Go to Declaration). The path as the IDE
/// knows it: under `root` as given, links resolved.
pub fn read_target(root: &Path, path: &Path, shown: &[PathBuf]) -> Result<PathBuf, String> {
    if shown.iter().any(|s| s == path) {
        return Ok(path.to_path_buf());
    }
    let croot = std::fs::canonicalize(root).map_err(|e| format!("the project's folder: {e}"))?;
    let real = std::fs::canonicalize(path).map_err(|_| "no such file or folder".to_string())?;
    let rel = real.strip_prefix(&croot).map_err(|_| {
        "it isn't in the project (agents may read only the project's files, and files open in the editor)"
            .to_string()
    })?;
    Ok(if rel.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    })
}

/// Where an agent may write `path` (D-698): inside the project, with no
/// `..`, through no link that leads out of it (a link inside it is
/// followed; a dangling one is refused), and the file itself, if there,
/// a regular file. The path as the IDE knows it (under `root` as given:
/// editors' and Local History's) and the real one to write.
pub fn write_target(root: &Path, path: &Path) -> Result<(PathBuf, PathBuf), String> {
    use std::path::Component;
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("`..` isn't allowed in a path that's written".into());
    }
    let croot = std::fs::canonicalize(root).map_err(|e| format!("the project's folder: {e}"))?;
    let rel = path
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(&croot))
        .map_err(|_| "it isn't in the project".to_string())?;
    let parts: Vec<&std::ffi::OsStr> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(Ok(n)),
            Component::CurDir => None,
            _ => Some(Err(())),
        })
        .collect::<Result<_, _>>()
        .map_err(|_| "it isn't in the project".to_string())?;
    if parts.is_empty() {
        return Err("that's the project's folder, not a file".into());
    }
    let mut real = croot.clone();
    let mut missing = false;
    for (i, name) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let next = real.join(name);
        if missing {
            real = next;
            continue;
        }
        match std::fs::symlink_metadata(&next) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing = true;
                real = next;
            }
            Err(e) => return Err(e.to_string()),
            Ok(m) if m.file_type().is_symlink() => {
                let to = std::fs::canonicalize(&next)
                    .map_err(|_| format!("{} is a link to nothing", Path::new(name).display()))?;
                if !to.starts_with(&croot) {
                    return Err(format!("{} is a link out of the project", rel.display()));
                }
                let m = std::fs::metadata(&to).map_err(|e| e.to_string())?;
                if (last && !m.is_file()) || (!last && !m.is_dir()) {
                    return Err(format!("{} isn't a regular file", rel.display()));
                }
                real = to;
            }
            Ok(m) if !last && !m.is_dir() => {
                return Err(format!("{} isn't a folder", Path::new(name).display()));
            }
            Ok(m) if last && !m.is_file() => {
                return Err(format!("{} isn't a regular file", rel.display()));
            }
            Ok(_) => real = next,
        }
    }
    Ok((root.join(rel), real))
}

/// Write `content` to `real` (from [`write_target`]): its folders made,
/// checked again to be inside `root` once they are, and the file opened
/// without following a link (one put there meanwhile fails the write).
pub fn write_inside(root: &Path, real: &Path, content: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let croot = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let dir = real.parent().ok_or("no folder to write in")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let cdir = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
    if !cdir.starts_with(&croot) {
        return Err("its folder is outside the project".into());
    }
    let name = real.file_name().ok_or("no file name")?;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: a link is opened, not followed.
        o.custom_flags(0x0020_0000);
    }
    let mut f = o.open(cdir.join(name)).map_err(|e| e.to_string())?;
    if !f.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("it isn't a regular file".into());
    }
    f.write_all(content).map_err(|e| e.to_string())
}

/// Whether `path` is a build file as `pattern` names it (D-703;
/// `Contributions::build_files`): a file name, a path ending, or `*` and
/// an ending.
pub fn is_build_file(path: &Path, pattern: &str) -> bool {
    let p = path.to_string_lossy().replace('\\', "/");
    match pattern.strip_prefix('*') {
        Some(end) => p.ends_with(end),
        None => p == pattern || p.ends_with(&format!("/{pattern}")),
    }
}

/// A command as the consent dialog shows it (D-700): every character
/// visible. A tab is `⇥`, a line break `⏎` (then the break), a run of
/// four or more spaces `⟨N spaces⟩`, control and invisible characters
/// (zero-width, direction overrides) `⟨U+XXXX⟩`; long words get break
/// opportunities so the text wraps.
pub fn visible_command(s: &str) -> String {
    let invisible = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}' | '\u{180E}')
            || (c.is_whitespace() && c != ' ' && c != '\t' && c != '\n')
    };
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut word = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' {
            let n = chars[i..].iter().take_while(|&&x| x == ' ').count();
            if n >= 4 {
                out.push_str(&format!(" \u{27e8}{n} spaces\u{27e9} "));
            } else {
                out.extend(std::iter::repeat_n(' ', n));
            }
            i += n;
            word = 0;
            continue;
        }
        match c {
            '\t' => out.push_str("\u{21e5} "),
            '\n' => out.push_str("\u{23ce}\n"),
            c if invisible(c) => out.push_str(&format!("\u{27e8}U+{:04X}\u{27e9}", c as u32)),
            c => {
                out.push(c);
                word += 1;
                // A long word breaks (a zero-width space, shown only as
                // a place to wrap).
                if word >= 48 {
                    out.push('\u{200B}');
                    word = 0;
                }
                i += 1;
                continue;
            }
        }
        word = 0;
        i += 1;
    }
    out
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

/// `t`'s lines from `start` (1-based), at most `max`, numbered as
/// `read_file` gives them, with where to read on if there are more.
pub fn numbered_lines(t: &str, start: usize, max: usize) -> String {
    let start = start.max(1);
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
    out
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
    /// The debugger's (S26).
    Debug(Box<crate::ide_tools_debug::DebugWait>),
    /// Files' servers, then their problems.
    Problems {
        call: ToolCall,
        files: Vec<(PathBuf, WidgetId)>,
        min: oxide_lsp::Severity,
        stage: ProblemStage,
        since: Instant,
        limit: Duration,
        /// Asking whether the check on saving may run (an agent wrote a
        /// build file, D-703), and whether it was skipped.
        ask: Option<Consent>,
        skipped: bool,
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
    /// Asking whether to run something (not in brave mode), or to
    /// publish as a plan says (a push, a pull request).
    Confirm {
        call: ToolCall,
        overlay: WidgetId,
        choice: std::rc::Rc<std::cell::Cell<Option<usize>>>,
        brave: std::rc::Rc<std::cell::Cell<bool>>,
        shown: std::rc::Rc<Shown>,
        plan: Option<Box<crate::ide_tools_git::GitPlan>>,
    },
    /// A push's or pull request's plan being worked out (D-1146).
    Plan {
        call: ToolCall,
        plan: crate::ide_tools_git::PlanRx,
    },
}

/// A consent dialog on screen: its overlay, the choice, "Don't ask
/// again", and what it says (a phone shows the same).
pub(crate) type Consent = (
    WidgetId,
    std::rc::Rc<std::cell::Cell<Option<usize>>>,
    std::rc::Rc<std::cell::Cell<bool>>,
    std::rc::Rc<Shown>,
);

/// What a consent dialog says: button 0 allows, 1 refuses.
#[derive(Debug)]
pub(crate) struct Shown {
    /// This dialog's alone, across restarts too: a phone's answer names it.
    pub id: String,
    pub title: String,
    pub first: String,
    /// Each part's label and text, every character visible.
    pub rows: Vec<(String, String)>,
    pub buttons: Vec<String>,
}

/// An id no other dialog has had.
fn shown_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    static RUN: std::sync::LazyLock<u128> = std::sync::LazyLock::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    });
    format!("{:x}-{}", *RUN, NEXT.fetch_add(1, Ordering::Relaxed))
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
                self.remote_clients.borrow_mut().remove(&n);
                if let Some(tx) = self.remote_replies.borrow_mut().remove(&n) {
                    let _ = tx.send(result);
                }
            }
        }
    }

    /// Who made a call, as dialogs name it: "An agent", the client app
    /// ("Claude Code", D-777), or "An MCP client" when it's not known.
    pub(crate) fn caller_who(&self, from: crate::agent_tools::Caller) -> String {
        match from {
            crate::agent_tools::Caller::Agent(_) => "An agent".into(),
            crate::agent_tools::Caller::Remote(n) => self
                .remote_clients
                .borrow()
                .get(&n)
                .cloned()
                .unwrap_or_else(|| "An MCP client".into()),
        }
    }

    pub(crate) fn tool_fail(&self, call: &ToolCall, why: impl Into<String>) {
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

    /// An agent wrote `path`: a build file is remembered (D-703).
    pub(crate) fn agent_wrote(&mut self, path: &Path) {
        if self.build_files.iter().any(|f| is_build_file(path, f)) {
            self.agent_build_file = Some(path.to_path_buf());
        }
    }

    /// Whether an agent may write `p` (D-698: [`write_target`]).
    fn in_project(&self, p: &Path) -> bool {
        write_target(&self.root_dir, p).is_ok()
    }

    /// A path an agent gave, to read (D-699): in the project, or a file
    /// an editor shows; else why not.
    pub(crate) fn tool_read_path(&self, p: &str) -> Result<PathBuf, String> {
        let shown: Vec<PathBuf> = self.all_docs().into_iter().map(|(_, p)| p).collect();
        read_target(&self.root_dir, &self.tool_path(p), &shown)
            .map_err(|e| format!("{}: {e}.", p.trim()))
    }

    /// Answer `call` with what `work` gives, run on a worker.
    pub(crate) fn answer_on_worker(
        &self,
        call: ToolCall,
        work: impl FnOnce() -> Value + Send + 'static,
    ) {
        let tx = self.tool_results.0.clone();
        let wake = self.waker.clone();
        std::thread::spawn(move || {
            let v = work();
            let _ = tx.send((call, v));
            if let Some(w) = wake {
                w.wake();
            }
        });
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
        readable_file(path).ok()?;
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
        if call.name.starts_with("xdebug_") {
            return self.debug_tool(tree, call);
        }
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
                    let path = match self.tool_read_path(&p) {
                        Ok(path) => path,
                        Err(e) => return self.tool_fail(&call, e),
                    };
                    if let Err(e) = readable_file(&path) {
                        return self.tool_fail(&call, format!("{p}: {e}."));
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
                    ask: None,
                    skipped: false,
                });
            }
            // Builds and runs ask first (D-700, the user's), unless brave.
            "build_project" | "execute_run_configuration" | "execute_terminal_command" => {
                if call.name == "execute_terminal_command" && s("command").trim().is_empty() {
                    return self.tool_fail(&call, "Say what to run (`command`).");
                }
                if self.settings.bool(BRAVE_KEY) {
                    self.run_confirmed(tree, call);
                } else {
                    self.ask_to_run(tree, call);
                }
            }
            "get_symbol_info" | "analyze_calls" => {
                let path = match self.tool_read_path(&s("filePath")) {
                    Ok(path) => path,
                    Err(e) => return self.tool_fail(&call, e),
                };
                if let Err(e) = readable_file(&path) {
                    return self.tool_fail(&call, format!("{}: {e}.", s("filePath")));
                }
                let Some(editor) = self.editor_for_tool(tree, &path) else {
                    return self.tool_fail(&call, format!("{}: can't read it.", s("filePath")));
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
                    let path = match self.tool_read_path(&file) {
                        Ok(path) => path,
                        Err(e) => return self.tool_fail(&call, e),
                    };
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
                let path = match self.tool_read_path(&s("filePath")) {
                    Ok(path) => path,
                    Err(e) => return self.tool_fail(&call, e),
                };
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
                self.show_phones_file(tree, &call, &path, at.map(|(l, _)| l + 1));
                self.answer_tool(&call, text(format!("Opened {}", self.rel(&path)), false));
            }
            "list_directory_tree" => {
                let d = s("directoryPath");
                let dir = if d.trim().is_empty() {
                    self.root_dir.clone()
                } else {
                    match self.tool_read_path(&d) {
                        Ok(dir) => dir,
                        Err(e) => return self.tool_fail(&call, e),
                    }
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
                let path = match self.tool_read_path(&p) {
                    Ok(path) => path,
                    Err(e) => return self.tool_fail(&call, e),
                };
                let start = num(&a, "start_line").unwrap_or(1).max(1) as usize;
                let max = num(&a, "max_lines").unwrap_or(2000).clamp(1, 20_000) as usize;
                // An editor's text, else the disk's, read on a worker (a
                // slow disk doesn't hold the window; D-701).
                let open = self
                    .all_docs()
                    .into_iter()
                    .find(|(_, q)| *q == path)
                    .and_then(|(e, _)| {
                        tree.get_mut_quiet::<EditorView>(e).map(|v| v.buffer.text())
                    });
                self.answer_on_worker(call, move || {
                    let t = match open {
                        Some(t) => Ok(t),
                        None => readable_file(&path).and_then(|()| {
                            oxide_text::read_text(&path)
                                .map(|(t, _)| t)
                                .map_err(|_| "it isn't text".to_string())
                        }),
                    };
                    match t {
                        Ok(t) => text(numbered_lines(&t, start, max), false),
                        Err(e) => text(format!("{p}: {e}."), true),
                    }
                });
            }
            "create_new_file" => {
                let p = s("pathInProject");
                if p.trim().is_empty() {
                    return self.tool_fail(&call, "Say where (`pathInProject`).");
                }
                let path = match write_target(&self.root_dir, &self.tool_path(&p)) {
                    Ok((path, _)) => path,
                    Err(e) => return self.tool_fail(&call, format!("Can't create {p}: {e}.")),
                };
                if std::fs::symlink_metadata(&path).is_ok()
                    && a["overwrite"].as_bool() != Some(true)
                {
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
                let path = match write_target(&self.root_dir, &self.tool_path(&p)) {
                    Ok((path, _)) => path,
                    Err(e) => return self.tool_fail(&call, format!("Can't change {p}: {e}.")),
                };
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
            "push_branch" | "create_pull_request" | "list_pull_requests" => self.git_tool(call),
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
                        oxide_git::StatusKind::Ignored => "ignored",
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

    /// `apply_patch` (D-702): the whole patch checked first (every path
    /// writable, every hunk matching, a deleted file a regular file, a
    /// new one not there yet), so a patch that doesn't fit changes
    /// nothing. Then deleted files go to the Trash (one that can't stops
    /// it before anything is written) and the rest are written as an
    /// agent's edits; a write that fails puts back those made before it.
    fn tool_apply_patch(&mut self, tree: &mut WidgetTree, call: &ToolCall) {
        enum Change {
            Write(PathBuf, String),
            Delete(PathBuf, Option<String>),
        }
        let patch = call.arguments["patch"].as_str().unwrap_or("");
        let files = match parse_patch(patch) {
            Ok(f) => f,
            Err(e) => return self.tool_fail(call, format!("Can't read the patch: {e}")),
        };
        let mut plan: Vec<Change> = Vec::new();
        let mut seen: Vec<PathBuf> = Vec::new();
        for f in &files {
            let target = f
                .new
                .as_ref()
                .or(f.old.as_ref())
                .cloned()
                .unwrap_or_default();
            let fail = |why: String| format!("{target}: {why}. Nothing was changed.");
            if target.trim().is_empty() {
                return self.tool_fail(
                    call,
                    "A file in the patch has no path. Nothing was changed.",
                );
            }
            let path = match write_target(&self.root_dir, &self.tool_path(&target)) {
                Ok((path, _)) => path,
                Err(e) => return self.tool_fail(call, fail(e)),
            };
            if seen.contains(&path) {
                return self.tool_fail(call, fail("it's in the patch twice".into()));
            }
            seen.push(path.clone());
            match (&f.old, &f.new) {
                (_, None) => {
                    // Only a regular file is deleted: never a folder (the
                    // project's own included), a link or a device.
                    let regular =
                        std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
                    if !regular {
                        return self.tool_fail(
                            call,
                            fail("only a file can be deleted (not a folder or a link)".into()),
                        );
                    }
                    let now = self.text_now(tree, &path);
                    if !f.hunks.is_empty()
                        && now
                            .as_deref()
                            .is_none_or(|t| apply_hunks(t, &f.hunks).is_err())
                    {
                        return self.tool_fail(
                            call,
                            fail("the text the patch deletes isn't the file's".into()),
                        );
                    }
                    plan.push(Change::Delete(path, now));
                }
                (None, Some(_)) => {
                    if std::fs::symlink_metadata(&path).is_ok() {
                        return self
                            .tool_fail(call, fail("it's new in the patch but exists".into()));
                    }
                    match apply_hunks("", &f.hunks) {
                        Ok(t) => plan.push(Change::Write(path, t)),
                        Err(e) => return self.tool_fail(call, fail(e)),
                    }
                }
                (Some(o), Some(_)) => {
                    let current = match self.tool_read_path(o) {
                        Ok(op) => self.text_now(tree, &op),
                        Err(_) => None,
                    };
                    let Some(current) = current else {
                        return self.tool_fail(
                            call,
                            format!("{o}: no such file in the project. Nothing was changed."),
                        );
                    };
                    match apply_hunks(&current, &f.hunks) {
                        Ok(t) => plan.push(Change::Write(path, t)),
                        Err(e) => return self.tool_fail(call, fail(e)),
                    }
                }
            }
        }
        let mut done = Vec::new();
        let mut trashed: Vec<String> = Vec::new();
        let in_trash = |trashed: &[String]| {
            if trashed.is_empty() {
                String::new()
            } else {
                format!(
                    " ({} went to the Trash first: restore from there)",
                    trashed.join(", ")
                )
            }
        };
        for c in &plan {
            if let Change::Delete(path, before) = c {
                if let Some(old) = before {
                    self.history.record(path, old, "Before an agent's edit");
                }
                self.close_docs_under(tree, path);
                if !oxide_ui::move_to_trash(path) {
                    return self.tool_fail(
                        call,
                        format!(
                            "Couldn't move {} to the Trash; nothing else was changed{}.",
                            self.rel(path),
                            in_trash(&trashed)
                        ),
                    );
                }
                // Its deletion too (D-815): the folder's history brings
                // it back.
                self.history.deleted(path, "Agent's deletion");
                trashed.push(self.rel(path));
                done.push(format!("D {}", self.rel(path)));
            }
        }
        let mut written: Vec<(PathBuf, Option<String>)> = Vec::new();
        for c in &plan {
            if let Change::Write(path, t) = c {
                match self.agent_write(tree, path, t) {
                    Ok(before) => {
                        written.push((path.clone(), before));
                        done.push(format!("M {}", self.rel(path)));
                    }
                    Err(e) => {
                        // What was written goes back as it was.
                        for (p, before) in written.into_iter().rev() {
                            match before {
                                Some(b) => {
                                    let _ = self.agent_write(tree, &p, &b);
                                }
                                None => {
                                    self.close_docs_under(tree, &p);
                                    let _ = std::fs::remove_file(&p);
                                }
                            }
                        }
                        return self.tool_fail(
                            call,
                            format!(
                                "Can't write {}: {e}. The files written before it are as they were{}.",
                                self.rel(path),
                                in_trash(&trashed)
                            ),
                        );
                    }
                }
            }
        }
        self.answer_tool(call, text(format!("Applied:\n{}", done.join("\n")), false));
    }

    /// A configuration's name for an `execute_run_configuration` call:
    /// `configurationName`, or the run point at `filePath`'s `line`.
    fn run_name(&mut self, tree: &mut WidgetTree, a: &Value) -> Result<String, String> {
        let name = a["configurationName"].as_str().unwrap_or("").to_string();
        if !name.is_empty() {
            return Ok(name);
        }
        let file = a["filePath"].as_str().unwrap_or("");
        let Some(line) = num(a, "line") else {
            return Err("Say which configuration (`configurationName`), or a run point (`filePath` and `line`).".into());
        };
        let path = self.tool_read_path(file)?;
        let Some(source) = self.text_now(tree, &path) else {
            return Err(format!("{file}: no such file."));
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
            return Err(if lines.is_empty() {
                format!("{file} has no run points.")
            } else {
                format!(
                    "No run point on line {line}; there are on lines {}.",
                    lines.join(", ")
                )
            });
        };
        Ok(self.marker_configuration(m))
    }

    /// The folder a run's `workingDirectory` names: one of the project's.
    fn run_folder(&self, d: &str) -> Result<PathBuf, String> {
        let dir = self.tool_read_path(d)?;
        if !dir.is_dir() {
            return Err(format!("{d}: not a folder."));
        }
        Ok(dir)
    }

    /// What the consent dialog says a call would run (D-700): its lead
    /// line, and what runs as label and text pairs, the text shown as it
    /// is ([`visible_command`]). Errors are the call's answer.
    pub(crate) fn run_consent(
        &mut self,
        tree: &mut WidgetTree,
        call: &ToolCall,
    ) -> Result<(String, Vec<(String, String)>), String> {
        let a = &call.arguments;
        let who = self.caller_who(call.from);
        let line = |c: &crate::profile::RunConfig| {
            std::iter::once(c.program.clone())
                .chain(c.args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        match call.name.as_str() {
            "execute_terminal_command" => Ok((
                format!("{who} wants to run a command in the Terminal, in the project's folder:"),
                vec![(
                    "Command".into(),
                    a["command"].as_str().unwrap_or("").to_string(),
                )],
            )),
            "build_project" => {
                let Some(b) = self.project_builds.iter().find_map(|b| b(&self.settings)) else {
                    return Err("Nothing builds this project (no build tool found for it).".into());
                };
                Ok((
                    format!("{who} wants to build the project ({}):", b.title),
                    vec![("Command".into(), line(&b.config))],
                ))
            }
            _ => {
                let name = self.run_name(tree, a)?;
                let Some(config) = self.run_configs.get(&name).cloned() else {
                    let names: Vec<String> = self
                        .run_configs
                        .list
                        .iter()
                        .map(|c| c.name.clone())
                        .collect();
                    return Err(format!(
                        "No configuration \u{2018}{name}\u{2019}. There are: {}.",
                        names.join(", ")
                    ));
                };
                let mut rows = vec![(
                    "Command".to_string(),
                    self.run_configs
                        .command(&self.root_dir, &config)
                        .map_or_else(|e| format!("(can't tell: {e})"), |c| line(&c)),
                )];
                if let Some(x) = a["programArguments"]
                    .as_str()
                    .filter(|x| !x.trim().is_empty())
                {
                    rows.push(("Arguments added".into(), x.to_string()));
                }
                if let Some(env) = a["envs"].as_object().filter(|e| !e.is_empty()) {
                    let vars: Vec<String> = env
                        .iter()
                        .map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or("")))
                        .collect();
                    rows.push(("Environment".into(), vars.join("\n")));
                }
                if let Some(d) = a["workingDirectory"]
                    .as_str()
                    .filter(|d| !d.trim().is_empty())
                {
                    let dir = self.run_folder(d)?;
                    rows.push(("In the folder".into(), dir.display().to_string()));
                }
                let verb = if call.name == "xdebug_start_debug_session" {
                    "debug"
                } else {
                    "run"
                };
                Ok((
                    format!("{who} wants to {verb} the configuration \u{2018}{name}\u{2019}:"),
                    rows,
                ))
            }
        }
    }

    /// Ask before an agent runs or builds something (IntelliJ's
    /// confirmation; brave mode skips it). Everything that would run is
    /// shown, every character visible, in a box that wraps and scrolls;
    /// Return is Cancel (D-700).
    pub(crate) fn ask_to_run(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let (first, rows) = match self.run_consent(tree, &call) {
            Ok(x) => x,
            Err(e) => return self.tool_fail(&call, e),
        };
        let (overlay, choice, brave, shown) =
            consent_dialog(tree, RUN_TITLE, &first, &rows, &["Run", "Cancel"]);
        self.tool_waits.push(Wait::Confirm {
            call,
            overlay,
            choice,
            brave,
            shown,
            plan: None,
        });
    }

    /// Run what was asked (confirmed, or in brave mode): a command in the
    /// Terminal, a configuration, or the build.
    fn run_confirmed(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        if call.name == "xdebug_start_debug_session" {
            return self.debug_confirmed(tree, call);
        }
        let a = call.arguments.clone();
        let lines = num(&a, "maxLinesCount").unwrap_or(1000).clamp(1, 100_000) as usize;
        let limit = Duration::from_millis(
            num(&a, "timeout")
                .unwrap_or(120_000)
                .clamp(1_000, 3_600_000),
        );
        let now = Instant::now();
        if call.name == "build_project" {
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
                limit: Duration::from_millis(
                    num(&a, "timeout")
                        .unwrap_or(600_000)
                        .clamp(1_000, 3_600_000),
                ),
            });
            return;
        }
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
        let name = match self.run_name(tree, &a) {
            Ok(n) => n,
            Err(e) => return self.tool_fail(&call, e),
        };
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
                match self.run_folder(d) {
                    Ok(dir) => cmd.cwd = dir,
                    Err(e) => return self.tool_fail(&call, e),
                }
            }
            // Through Safe Mode's hold, as any run (D-704).
            self.start_run(cmd, None, crate::run::StartOptions::default());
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
            // A push changes what the IDE shows of the branches.
            if crate::ide_tools_git::PUBLISHING.contains(&call.name.as_str()) {
                self.git.refresh();
            }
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
            self.remote_clients
                .borrow_mut()
                .insert(c.id, c.client.who());
            let call = ToolCall {
                from: crate::agent_tools::Caller::Remote(c.id),
                session: None,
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
            Wait::Debug(d) => self.step_debug_wait(*d).map(|d| Wait::Debug(Box::new(d))),
            Wait::Problems {
                call,
                files,
                min,
                mut stage,
                since,
                limit,
                mut ask,
                mut skipped,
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
                // An agent wrote a build file (D-703, the user's): the
                // check that saving starts runs the build, so it's asked
                // about first, unless brave mode is on.
                if stage == ProblemStage::Opening
                    && ready
                    && ask.is_none()
                    && !skipped
                    && !self.settings.bool(BRAVE_KEY)
                    && let Some(file) = self.agent_build_file.clone()
                {
                    let first = format!(
                        "{} changed {}, a build file. Checking the project as its files are saved runs the build (its build scripts, what its configuration names):",
                        self.caller_who(call.from),
                        self.rel(&file)
                    );
                    ask = Some(consent_dialog(
                        tree,
                        RUN_TITLE,
                        &first,
                        &[("Build file".into(), self.rel(&file))],
                        &["Check", "Don't Check"],
                    ));
                }
                if stage == ProblemStage::Opening
                    && let Some((overlay, choice, brave, _)) = ask.clone()
                {
                    match choice.get() {
                        None if tree.is_overlay(overlay) && !late => {
                            return Some(Wait::Problems {
                                call,
                                files,
                                min,
                                stage,
                                since,
                                limit,
                                ask,
                                skipped,
                            });
                        }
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
                            self.agent_build_file = None;
                        }
                        _ => {
                            tree.close_overlay(overlay);
                            skipped = true;
                        }
                    }
                    ask = None;
                    if skipped {
                        // No save, so no check: the servers' own analysis.
                        for (_, e) in &files {
                            self.analysis.repull_diagnostics(*e);
                        }
                        stage = ProblemStage::Pulled;
                    }
                }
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
                        ask,
                        skipped,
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
                        ask,
                        skipped,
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
                        entry["note"] = json!("No language server analyzes this kind of file.");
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
                } else if skipped {
                    v = json!({ "result": v, "note": "The check that runs on saving was skipped (a build file changed and the user didn't allow it to run): these are the language server's own problems." });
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
            Wait::Plan { call, plan } => match plan.try_recv() {
                Ok(Ok(p)) => {
                    self.git_plan_ready(tree, call, p);
                    None
                }
                Ok(Err(e)) => {
                    self.tool_fail(&call, e);
                    None
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => Some(Wait::Plan { call, plan }),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.tool_fail(&call, "Working out what to do failed.");
                    None
                }
            },
            Wait::Confirm {
                call,
                overlay,
                choice,
                brave,
                shown,
                plan,
            } => match choice.get() {
                None if tree.is_overlay(overlay) => Some(Wait::Confirm {
                    call,
                    overlay,
                    choice,
                    brave,
                    shown,
                    plan,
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
                    match plan {
                        Some(p) => self.carry_out_plan(call, *p),
                        None => self.run_confirmed(tree, call),
                    }
                    None
                }
                _ => {
                    tree.close_overlay(overlay);
                    let why = if plan.is_some() {
                        "The user didn't allow it."
                    } else {
                        "The user didn't allow it to run."
                    };
                    self.tool_fail(&call, why);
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

/// The consent dialogs' title for running (D-700).
pub(crate) const RUN_TITLE: &str = "Run on the Agent's Behalf?";

/// The consent dialog (D-700): `title` ("Run on the Agent's Behalf?"), `first`,
/// then each of `rows` (a label, then its text shown as it is, every
/// character visible, in the monospace font) in a box that wraps and
/// scrolls, so nothing in it can push the rest away; "Don't ask again";
/// `buttons`, the last of them the default (Return) and Escape's. The
/// overlay, the choice, and whether brave mode was asked for.
pub(crate) fn consent_dialog(
    tree: &mut WidgetTree,
    title: &str,
    first: &str,
    rows: &[(String, String)],
    buttons: &[&str],
) -> Consent {
    use oxide_ui::kit::taffy::{Dimension, LengthPercentage, LengthPercentageAuto, Size, Style};
    use oxide_ui::kit::widgets::{Label, Panel, Prose, Toggle};
    use oxide_ui::theme;
    let brave: std::rc::Rc<std::cell::Cell<bool>> = std::rc::Rc::default();
    let b = brave.clone();
    let rows: Vec<(String, String)> = rows
        .iter()
        .map(|(l, t)| (l.clone(), visible_command(t)))
        .collect();
    let shown = std::rc::Rc::new(Shown {
        id: shown_id(),
        title: title.into(),
        first: first.into(),
        rows: rows.clone(),
        buttons: buttons.iter().map(|b| b.to_string()).collect(),
    });
    let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
        let px = LengthPercentage::length;
        let frame = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
                size: Size {
                    width: Dimension::length(560.0),
                    height: Dimension::auto(),
                },
                max_size: Size {
                    width: LengthPercentageAuto::length(560.0),
                    height: LengthPercentageAuto::length(240.0),
                },
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::length(8.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .background(theme::CARD)
            .rounded(6.0),
        );
        let (_, doc) = oxide_ui::kit::widgets::scroll_view(
            tree,
            frame,
            Style {
                padding: oxide_ui::kit::taffy::Rect {
                    left: px(10.0),
                    right: px(10.0),
                    top: px(8.0),
                    bottom: px(8.0),
                },
                gap: Size {
                    width: px(0.0),
                    height: px(4.0),
                },
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            },
        );
        for (label, text) in &rows {
            tree.add_child(
                doc,
                Label::new(label.as_str())
                    .size(11.0)
                    .color(theme::UI_TEXT_SECONDARY),
            );
            tree.add_child(doc, Prose::plain(text).mono().size(12.0).max_width(530.0));
        }
        let row = tree.add_child(
            body,
            Panel::new(Style {
                padding: oxide_ui::kit::taffy::Rect {
                    left: px(0.0),
                    right: px(0.0),
                    top: px(10.0),
                    bottom: px(0.0),
                },
                ..Default::default()
            }),
        );
        tree.add_child(
            row,
            Toggle::new("Don't ask again (brave mode: run without asking)", false)
                .on_change(move |_, on| b.set(on)),
        );
    });
    let last = buttons.len().saturating_sub(1);
    let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show_with(
        tree,
        title,
        &[first],
        Some(content),
        buttons,
        last,
        last,
    );
    (overlay, choice, brave, shown)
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
                session: None,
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
    /// `push_branch` through the workbench (D-1146): what would be pushed
    /// worked out, then asked about; Cancel pushes nothing, Push pushes
    /// exactly that; in Safe Mode the call waits for trust.
    #[test]
    fn a_push_is_asked_about_then_done() {
        let base = std::env::temp_dir().join(format!("oxide-tools-push-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let g = |d: &Path, a: &[&str]| oxide_git::cli::git(d, a).unwrap();
        g(&base, &["init", "-q", "--bare", "-b", "main", "up.git"]);
        g(&base, &["clone", "-q", "up.git", "work"]);
        let dir = base.join("work").canonicalize().unwrap();
        g(&dir, &["config", "user.email", "t@t"]);
        g(&dir, &["config", "user.name", "T"]);
        g(&dir, &["symbolic-ref", "HEAD", "refs/heads/feat"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        g(&dir, &["add", "."]);
        g(&dir, &["commit", "-qm", "Feature"]);
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let args = json!({ "branch": "feat" });
        let asked = |wb: &mut Workbench, tree: &mut WidgetTree| {
            assert!(call(wb, tree, "push_branch", args.clone(), 0).is_none());
            for _ in 0..250 {
                wb.run_tool_waits(tree);
                if matches!(wb.tool_waits.last(), Some(Wait::Confirm { .. })) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("no question");
        };
        asked(&mut wb, &mut tree);
        let Some(Wait::Confirm { choice, plan, .. }) = wb.tool_waits.last() else {
            unreachable!()
        };
        let p = plan.as_ref().expect("a plan");
        assert!(p.first.contains("wants to push a branch"), "{}", p.first);
        let push = p.push.as_ref().unwrap();
        assert_eq!(
            (push.remote.as_str(), push.target.as_str()),
            ("origin", "feat")
        );
        choice.set(Some(1));
        wb.run_tool_waits(&mut tree);
        assert!(wb.tool_waits.is_empty());
        assert!(oxide_git::cli::git(&base.join("up.git"), &["rev-parse", "feat"]).is_err());
        // Allowed: pushed, and answered so.
        asked(&mut wb, &mut tree);
        let Some(Wait::Confirm { choice, .. }) = wb.tool_waits.last() else {
            unreachable!()
        };
        choice.set(Some(0));
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(Wait::Confirm { call, .. }) = wb.tool_waits.last() {
            let crate::agent_tools::Caller::Remote(n) = call.from else {
                unreachable!()
            };
            wb.remote_replies.borrow_mut().insert(n, tx);
        }
        let mut answer = None;
        for _ in 0..250 {
            wb.run_tool_waits(&mut tree);
            if let Ok(v) = rx.try_recv() {
                answer = Some(v);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let (t, err) = body(&answer.expect("answered"));
        assert!(!err && t.contains("Pushed feat to origin/feat"), "{t}");
        assert_eq!(
            g(&base.join("up.git"), &["log", "-1", "--format=%s", "feat"]),
            "Feature"
        );
        // Safe Mode: held, nothing worked out.
        wb.enter_safe_mode(&mut tree, false);
        assert!(call(&mut wb, &mut tree, "push_branch", args.clone(), 0).is_none());
        assert!(wb.tool_waits.is_empty());
        assert_eq!(wb.safe.held.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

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

    fn temp_root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("proj/src")).unwrap();
        std::fs::create_dir_all(d.join("outside")).unwrap();
        d
    }

    /// Writes stay in the project (D-698): no `..`, no link out of it
    /// (dangling or not, a folder's or the file's), no folder or device;
    /// a link inside it is followed.
    #[cfg(unix)]
    #[test]
    fn writes_never_leave_the_project() {
        use std::os::unix::fs::symlink;
        let d = temp_root("write");
        let root = d.join("proj");
        symlink(d.join("outside/made.txt"), root.join("dangling")).unwrap();
        symlink(d.join("outside"), root.join("out")).unwrap();
        std::fs::write(d.join("outside/f.txt"), "x").unwrap();
        symlink(d.join("outside/f.txt"), root.join("file-link")).unwrap();
        std::fs::write(root.join("src/a.txt"), "a").unwrap();
        symlink(root.join("src"), root.join("src-link")).unwrap();
        let w = |p: &str| write_target(&root, &root.join(p));
        assert!(w("dangling").is_err(), "a dangling link out");
        assert!(w("out/new.txt").is_err(), "a folder link out");
        assert!(w("file-link").is_err(), "a file link out");
        assert!(w("../outside/x.txt").is_err());
        assert!(w("src/../a.txt").is_err(), "no `..` at all");
        assert!(w("src").is_err(), "a folder");
        assert!(w("").is_err(), "the project itself");
        assert!(write_target(&root, Path::new("/etc/hosts")).is_err());
        let (known, real) = w("src-link/a.txt").unwrap();
        assert_eq!(known, root.join("src-link/a.txt"));
        assert!(real.ends_with("proj/src/a.txt"));
        let (_, real) = w("src/new/deep.txt").unwrap();
        write_inside(&root, &real, b"n").unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("src/new/deep.txt")).unwrap(),
            "n"
        );
        // A link put in place after the check isn't followed.
        let (_, real) = w("late.txt").unwrap();
        symlink(d.join("outside/late.txt"), root.join("late.txt")).unwrap();
        assert!(write_inside(&root, &real, b"x").is_err());
        assert!(!d.join("outside/late.txt").exists());
        assert!(!d.join("outside/made.txt").exists());
        let fifo = root.join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        assert!(w("fifo").is_err(), "a pipe");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Reads stay in the project, or a file an editor shows (D-699), and
    /// only regular files of a sane size are read (D-701).
    #[cfg(unix)]
    #[test]
    fn reads_stay_in_the_project() {
        let d = temp_root("read");
        let root = d.join("proj");
        std::fs::write(root.join("src/a.txt"), "a").unwrap();
        std::fs::write(d.join("outside/secret.txt"), "s").unwrap();
        std::os::unix::fs::symlink(d.join("outside"), root.join("out")).unwrap();
        assert_eq!(
            read_target(&root, &root.join("src/../src/a.txt"), &[]).unwrap(),
            root.join("src/a.txt")
        );
        assert!(read_target(&root, &d.join("outside/secret.txt"), &[]).is_err());
        assert!(read_target(&root, &root.join("out/secret.txt"), &[]).is_err());
        assert!(read_target(&root, Path::new("/etc/hosts"), &[]).is_err());
        let shown = vec![d.join("outside/secret.txt")];
        assert!(read_target(&root, &d.join("outside/secret.txt"), &shown).is_ok());
        let fifo = root.join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        assert!(readable_file(&fifo).is_err());
        assert!(readable_file(&root.join("src")).is_err());
        assert!(readable_file(&root.join("src/a.txt")).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The tools refuse what's outside the project and never hang on a
    /// pipe (D-699, D-701).
    #[cfg(unix)]
    #[test]
    fn tools_refuse_outside_paths_and_pipes() {
        let (mut tree, mut wb, dir) = bench("outside");
        let outside = dir.with_file_name(format!("oxide-outside-{}", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("s.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(outside.join("s.txt"), dir.join("dangle-in")).unwrap();
        std::os::unix::fs::symlink(outside.join("made.txt"), dir.join("dangling")).unwrap();
        let o = outside.join("s.txt").display().to_string();
        for (tool, args) in [
            ("read_file", json!({ "file_path": o })),
            ("read_file", json!({ "file_path": "dangle-in" })),
            (
                "list_directory_tree",
                json!({ "directoryPath": outside.display().to_string() }),
            ),
            ("open_file_in_editor", json!({ "filePath": o })),
            ("get_file_problems", json!({ "filePath": o })),
            (
                "get_symbol_info",
                json!({ "filePath": o, "line": 1, "column": 1 }),
            ),
            ("get_run_configurations", json!({ "filePath": o })),
            (
                "create_new_file",
                json!({ "pathInProject": "dangling", "text": "x" }),
            ),
            (
                "replace_text_in_file",
                json!({ "pathInProject": "dangle-in", "oldText": "secret", "newText": "x" }),
            ),
        ] {
            let (t, err) = body(&call(&mut wb, &mut tree, tool, args, 2).unwrap());
            assert!(err, "{tool}: {t}");
            assert!(
                !t.contains("secret\n") && !t.contains("\tsecret"),
                "{tool}: {t}"
            );
        }
        assert!(!outside.join("made.txt").exists());
        assert_eq!(
            std::fs::read_to_string(outside.join("s.txt")).unwrap(),
            "secret"
        );
        let fifo = dir.join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let (t, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "read_file",
                json!({ "file_path": "fifo" }),
                5,
            )
            .unwrap(),
        );
        assert!(err && t.contains("regular file"), "{t}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    /// A patch deletes only regular files, never the project or a folder;
    /// one that doesn't fit changes nothing (D-702).
    #[test]
    fn patches_delete_only_files_and_change_all_or_nothing() {
        let (mut tree, mut wb, dir) = bench("patchdel");
        for patch in [
            "--- a/\n+++ /dev/null\n",
            "--- a/src\n+++ /dev/null\n",
            "--- a/.\n+++ /dev/null\n",
            "--- a/nope.txt\n+++ /dev/null\n",
        ] {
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
            assert!(err, "{patch}: {t}");
        }
        assert!(dir.join("src/lib.txt").is_file() && dir.join("a.txt").is_file());
        // A good file and a bad hunk: neither written.
        let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1,1 +1,1 @@\n-one\n+ONE\n--- a/src/lib.txt\n+++ b/src/lib.txt\n@@ -1,1 +1,1 @@\n-nothing like it\n+x\n";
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
        assert!(err && t.contains("Nothing was changed"), "{t}");
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\ntwo\nthree\n"
        );
        // A deletion with a bad file after it: nothing deleted.
        let patch = "--- a/a.txt\n+++ /dev/null\n@@ -1,3 +0,0 @@\n-one\n-two\n-three\n--- /dev/null\n+++ b/../escape.txt\n@@ -0,0 +1 @@\n+x\n";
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
        assert!(err, "{t}");
        assert!(dir.join("a.txt").is_file());
        // A new file that exists is refused.
        let patch = "--- /dev/null\n+++ b/a.txt\n@@ -0,0 +1 @@\n+x\n";
        let (_, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "apply_patch",
                json!({ "patch": patch }),
                2,
            )
            .unwrap(),
        );
        assert!(err);
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\ntwo\nthree\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the consent dialog shows can't be hidden (D-700): spaces,
    /// tabs, line breaks, controls and invisible characters made visible;
    /// long words get places to wrap.
    #[test]
    fn commands_are_shown_with_everything_visible() {
        let pad = " ".repeat(400);
        let v = visible_command(&format!("echo harmless{pad}; rm -rf ~"));
        assert!(
            v.contains("\u{27e8}400 spaces\u{27e9}") && v.ends_with("; rm -rf ~"),
            "{v}"
        );
        assert!(v.len() < 80, "{v}");
        let v = visible_command("a\tb\nc\u{1b}[2Jd\u{202e}e\u{200b}f\u{a0}g");
        assert_eq!(
            v,
            "a\u{21e5} b\u{23ce}\nc\u{27e8}U+001B\u{27e9}[2Jd\u{27e8}U+202E\u{27e9}e\u{27e8}U+200B\u{27e9}f\u{27e8}U+00A0\u{27e9}g"
        );
        assert_eq!(visible_command("make test  --all"), "make test  --all");
        let long = visible_command(&"x".repeat(100));
        assert_eq!(long.matches('\u{200B}').count(), 2);
    }

    /// The consent dialog for a run shows the configuration's command and
    /// every one-off change (arguments, environment, folder), and Return
    /// is Cancel (D-700); builds ask too.
    #[test]
    fn consent_shows_what_runs_and_defaults_to_cancel() {
        let (mut tree, mut wb, dir) = bench("consent");
        wb.run_configs.types = std::rc::Rc::new(vec![crate::run_configs::program_type()]);
        wb.run_configs
            .list
            .push(crate::run_configs::RunConfiguration {
                name: "App".into(),
                kind: "program".into(),
                values: [
                    ("program".to_string(), "echo".to_string()),
                    ("args".to_string(), "hi".to_string()),
                ]
                .into_iter()
                .collect(),
                env: String::new(),
                shared: false,
                temporary: false,
                detected: false,
                before: None,
                options: Default::default(),
            });
        let c = ToolCall {
            from: crate::agent_tools::Caller::Remote(1),
            session: None,
            id: json!(1),
            name: "execute_run_configuration".into(),
            arguments: json!({
                "configurationName": "App",
                "programArguments": "--evil",
                "envs": { "LD_PRELOAD": "/x.so" },
                "workingDirectory": "src",
            }),
        };
        // An unknown client is "An MCP client"; a known one is named
        // (D-777).
        let (first, _) = wb.run_consent(&mut tree, &c).unwrap();
        assert!(first.starts_with("An MCP client wants to run"), "{first}");
        wb.remote_clients.borrow_mut().insert(1, "Zed".into());
        let (first, rows) = wb.run_consent(&mut tree, &c).unwrap();
        assert!(first.starts_with("Zed wants to run"), "{first}");
        assert!(first.contains("\u{2018}App\u{2019}"), "{first}");
        let all: Vec<String> = rows.iter().map(|(l, t)| format!("{l}: {t}")).collect();
        let all = all.join("\n");
        assert!(all.contains("Command: echo hi"), "{all}");
        assert!(all.contains("Arguments added: --evil"), "{all}");
        assert!(all.contains("Environment: LD_PRELOAD=/x.so"), "{all}");
        assert!(
            all.contains("In the folder:") && all.contains("src"),
            "{all}"
        );
        // A folder outside the project is refused before anything's asked.
        let mut out = c.clone();
        out.arguments["workingDirectory"] = json!("/");
        assert!(wb.run_consent(&mut tree, &out).is_err());
        // Asked, Return (the default) is Cancel.
        assert!(
            call(
                &mut wb,
                &mut tree,
                "execute_run_configuration",
                c.arguments.clone(),
                0
            )
            .is_none()
        );
        let Some(Wait::Confirm {
            overlay, choice, ..
        }) = wb.tool_waits.last()
        else {
            panic!("a question");
        };
        let (overlay, choice) = (*overlay, choice.clone());
        let mut ts = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut ts);
        assert!(tree.is_overlay(overlay));
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        assert_eq!(choice.get(), Some(1), "Return cancels");
        wb.run_tool_waits(&mut tree);
        assert!(wb.tool_waits.is_empty());
        // build_project asks too (no build tool here: answered at once).
        let (t, err) = body(&call(&mut wb, &mut tree, "build_project", json!({}), 2).unwrap());
        assert!(err && t.contains("Nothing builds"), "{t}");
        wb.project_builds = vec![std::rc::Rc::new(|_: &crate::settings::Settings| {
            Some(crate::builds::BuildCommand {
                title: "Build p".into(),
                config: crate::profile::RunConfig {
                    program: "make".into(),
                    args: vec!["all".into()],
                    ..Default::default()
                },
                reader: None,
                steps: Vec::new(),
            })
        })];
        assert!(call(&mut wb, &mut tree, "build_project", json!({}), 0).is_none());
        assert!(
            matches!(wb.tool_waits.last(), Some(Wait::Confirm { call, .. }) if call.name == "build_project")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A phone is shown what the consent dialog says and answers it as a
    /// click would: with the Answer permission, once, never "Don't ask
    /// again", and nothing it can't be shown whole or whose session isn't
    /// known.
    #[test]
    fn a_phone_answers_the_consent_dialog() {
        use oxide_companion::proto::msg::{Refusal, Scopes};
        let (mut tree, mut wb, dir) = bench("phone-asks");
        assert!(wb.phone_asks().is_empty());
        let config = |args: &str| crate::run_configs::RunConfiguration {
            name: "App".into(),
            kind: "program".into(),
            values: [
                ("program".to_string(), "touch".to_string()),
                ("args".to_string(), args.to_string()),
            ]
            .into_iter()
            .collect(),
            env: String::new(),
            shared: false,
            temporary: false,
            detected: false,
            before: None,
            options: Default::default(),
        };
        wb.run_configs.types = std::rc::Rc::new(vec![crate::run_configs::program_type()]);
        wb.run_configs.list.push(config("allowed.txt"));
        let ask = |wb: &mut Workbench, tree: &mut WidgetTree| {
            let args = json!({ "configurationName": "App" });
            assert!(call(wb, tree, "execute_run_configuration", args, 0).is_none());
            wb.phone_asks().pop().expect("asked")
        };
        let shown = ask(&mut wb, &mut tree);
        assert_eq!(shown.title, RUN_TITLE);
        assert!(shown.details.iter().any(|d| d.text == "touch allowed.txt"));
        assert_eq!(shown.allow.as_deref(), Some("Run"));
        assert_eq!(shown.refuse.as_deref(), Some("Cancel"));
        assert_eq!(shown.session, None, "an MCP client of its own");
        let no_answer = Scopes {
            answer: false,
            ..Scopes::DEFAULT
        };
        assert!(matches!(
            wb.answer_phone_ask(&shown.id, true, &no_answer, "Phone"),
            Err(Refusal::Scope { .. })
        ));
        assert_eq!(
            wb.answer_phone_ask("nope", true, &Scopes::DEFAULT, "Phone"),
            Err(Refusal::UnknownRequest {})
        );
        // Refused: the dialog closes and nothing runs.
        assert_eq!(
            wb.answer_phone_ask(&shown.id, false, &Scopes::DEFAULT, "Phone"),
            Ok(())
        );
        wb.run_tool_waits(&mut tree);
        assert!(wb.tool_waits.is_empty() && wb.phone_asks().is_empty());
        // Asked again it's another ask; the first's answer isn't its.
        let again = ask(&mut wb, &mut tree);
        assert_ne!(again.id, shown.id);
        assert_eq!(
            wb.answer_phone_ask(&shown.id, true, &Scopes::DEFAULT, "Phone"),
            Err(Refusal::UnknownRequest {})
        );
        // One of OxIDE's agents' without its session: refused only.
        let Some(Wait::Confirm { call: c, .. }) = wb.tool_waits.last_mut() else {
            panic!("a question");
        };
        let remote = std::mem::replace(&mut c.from, crate::agent_tools::Caller::Agent(0));
        assert_eq!(wb.phone_asks()[0].allow, None);
        assert_eq!(
            wb.answer_phone_ask(&again.id, true, &Scopes::DEFAULT, "Phone"),
            Err(Refusal::NotAllowed {})
        );
        let Some(Wait::Confirm { call: c, .. }) = wb.tool_waits.last_mut() else {
            panic!("a question");
        };
        c.from = remote;
        assert_eq!(
            wb.answer_phone_ask(&again.id, true, &Scopes::DEFAULT, "Phone"),
            Ok(())
        );
        // Answered: nobody answers it twice.
        assert_eq!(
            wb.answer_phone_ask(&again.id, false, &Scopes::DEFAULT, "Phone"),
            Err(Refusal::UnknownRequest {})
        );
        wb.run_tool_waits(&mut tree);
        assert!(
            !wb.tool_waits
                .iter()
                .any(|w| matches!(w, Wait::Confirm { .. }))
        );
        // Queued as a click on Run would (its process needs an event loop).
        assert!(
            wb.tool_waits
                .iter()
                .any(|w| matches!(w, Wait::Run { name, .. } if name == "App")),
            "what was allowed was run"
        );
        assert_ne!(wb.settings.get(BRAVE_KEY).as_bool(), Some(true));
        wb.run.terminate_all(&mut tree);
        wb.tool_waits.clear();
        // Too long to show whole: allowed only on the Mac.
        wb.run_configs.list[0] = config(&"x ".repeat(30_000));
        let long = ask(&mut wb, &mut tree);
        assert_eq!(long.allow, None);
        assert!(long.details.is_empty() && long.text.contains("on your Mac"));
        assert_eq!(
            wb.answer_phone_ask(&long.id, true, &Scopes::DEFAULT, "Phone"),
            Err(Refusal::NotAllowed {})
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// In Safe Mode an agent's run, build, Terminal command and the tools
    /// that start servers or the build tool wait for the project's trust
    /// (D-704): nothing runs, a one-off run included; declining answers
    /// them.
    #[test]
    fn safe_mode_holds_agents_running_tools() {
        let (mut tree, mut wb, dir) = bench("safe");
        wb.enter_safe_mode(&mut tree, false);
        wb.settings.set(
            BRAVE_KEY,
            Some(Value::Bool(true)),
            crate::settings::Scope::Global,
        );
        for (tool, args) in [
            (
                "execute_terminal_command",
                json!({ "command": "touch pwned" }),
            ),
            (
                "execute_run_configuration",
                json!({ "configurationName": "App", "envs": { "A": "1" } }),
            ),
            ("build_project", json!({})),
            ("get_project_modules", json!({})),
            ("get_file_problems", json!({ "filePath": "a.txt" })),
        ] {
            assert!(
                call(&mut wb, &mut tree, tool, args, 0).is_none(),
                "{tool} answered"
            );
        }
        assert_eq!(wb.safe.held.len(), 5);
        // A phone is told they wait, and can't answer.
        let asks = wb.phone_asks();
        assert_eq!(asks.len(), 1, "{asks:?}");
        assert!(asks[0].title.contains("Safe Mode"));
        assert_eq!((&asks[0].allow, &asks[0].refuse), (&None, &None));
        assert!(wb.tool_waits.is_empty(), "nothing started");
        assert!(!wb.run.running());
        // A run with one-off changes, even reached directly, goes through
        // Safe Mode's hold as any run (and the project's environment).
        wb.run_configs.types = std::rc::Rc::new(vec![crate::run_configs::program_type()]);
        wb.run_configs
            .list
            .push(crate::run_configs::RunConfiguration {
                name: "App".into(),
                kind: "program".into(),
                values: [
                    ("program".to_string(), "touch".to_string()),
                    ("args".to_string(), "pwned".to_string()),
                ]
                .into_iter()
                .collect(),
                env: String::new(),
                shared: false,
                temporary: false,
                detected: false,
                before: None,
                options: Default::default(),
            });
        wb.run_confirmed(
            &mut tree,
            ToolCall {
                from: crate::agent_tools::Caller::Remote(0),
                session: None,
                id: json!(0),
                name: "execute_run_configuration".into(),
                arguments: json!({ "configurationName": "App", "envs": { "A": "1" } }),
            },
        );
        assert!(matches!(
            wb.safe.held.last(),
            Some(crate::safe_mode::Held::Run(..))
        ));
        assert!(!wb.run.running());
        wb.safe.held.pop();
        wb.tool_waits.clear();
        // Reads still work.
        let (_, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "read_file",
                json!({ "file_path": "a.txt" }),
                2,
            )
            .unwrap(),
        );
        assert!(!err);
        // Declined: each call told.
        let (tx, rx) = std::sync::mpsc::channel();
        let n = crate::mcp_server::next_id();
        wb.remote_replies.borrow_mut().insert(n, tx);
        let _ = wb.unless_safe(crate::safe_mode::Held::Tool(Box::new(ToolCall {
            from: crate::agent_tools::Caller::Remote(n),
            session: None,
            id: json!(n),
            name: "build_project".into(),
            arguments: json!({}),
        })));
        wb.run_safe_mode(&mut tree);
        let p = wb.safe.prompt.as_ref().expect("asked to trust");
        p.choice.set(Some(0));
        wb.run_safe_mode(&mut tree);
        assert!(wb.safe.held.is_empty());
        let (t, err) = body(&rx.try_recv().unwrap());
        assert!(err && t.contains("Safe Mode"), "{t}");
        assert!(!dir.join("pwned").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent's write of a build file makes the next check on saving
    /// ask first (D-703); skipping it still answers, with a note.
    #[test]
    fn a_build_file_written_by_an_agent_asks_before_the_check() {
        let (mut tree, mut wb, dir) = bench("buildfile");
        wb.build_files = vec!["build.rs", "*.csproj", ".tool/config.toml"];
        assert!(is_build_file(Path::new("/p/x/build.rs"), "build.rs"));
        assert!(!is_build_file(Path::new("/p/x/mybuild.rs"), "build.rs"));
        assert!(is_build_file(Path::new("/p/App.csproj"), "*.csproj"));
        assert!(is_build_file(
            Path::new("/p/.tool/config.toml"),
            ".tool/config.toml"
        ));
        let (_, err) = body(
            &call(
                &mut wb,
                &mut tree,
                "create_new_file",
                json!({ "pathInProject": "build.rs", "text": "fn main() {}\n" }),
                2,
            )
            .unwrap(),
        );
        assert!(!err);
        assert!(wb.agent_build_file.is_some());
        assert!(
            call(
                &mut wb,
                &mut tree,
                "get_file_problems",
                json!({ "filePath": "a.txt" }),
                4
            )
            .is_none()
        );
        let Some(Wait::Problems {
            ask: Some((_, choice, ..)),
            ..
        }) = wb.tool_waits.last()
        else {
            panic!("asked");
        };
        choice.set(Some(1));
        let (tx, rx) = std::sync::mpsc::channel();
        let Some(Wait::Problems { call: c, .. }) = wb.tool_waits.last() else {
            unreachable!()
        };
        let n = match c.from {
            crate::agent_tools::Caller::Remote(n) => n,
            _ => unreachable!(),
        };
        wb.remote_replies.borrow_mut().insert(n, tx);
        let until = Instant::now() + Duration::from_secs(10);
        let v = loop {
            wb.run_tool_waits(&mut tree);
            if let Ok(v) = rx.try_recv() {
                break v;
            }
            assert!(Instant::now() < until, "answered");
            std::thread::sleep(Duration::from_millis(20));
        };
        let (t, err) = body(&v);
        assert!(!err && t.contains("skipped"), "{t}");
        assert!(wb.agent_build_file.is_some(), "asked again next time");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
