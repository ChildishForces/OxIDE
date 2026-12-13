//! Text Tools, an example OxIDE plugin with code (ADR 0018):
//!
//! - inspection `todo`: `TODO` and `FIXME` in comments, as weak warnings
//!   (any file), with a quick fix that removes the comment where the
//!   file's type says its marker starts a comment (the world `inspector`,
//!   1.3);
//! - action `sort-lines`: sort the lines each caret's selection touches
//!   (all of them with one caret and no selection);
//! - action `remove-duplicate-lines`: drop repeated lines from the same;
//! - action `trim-trailing-whitespace`: in the editor's file, or in the
//!   files selected in the Project view, with an update step that enables
//!   it only where there's whitespace to trim (the world `actions`, 1.4);
//! - action `lorem-ipsum`, in Generate: placeholder text at every caret.
//!
//! For the host's tests, a text containing `__OXIDE_SPIN__` makes an
//! inspection loop forever: the host must stop it, not hang.

// Three worlds: `plugin` (and its `inspect` and `run-action`, which a host
// before 1.3 calls), `inspector` for inspections with fixes, `actions` for
// actions with an update step, places and several carets and files.
wit_bindgen::generate!({
    inline: "
        package local:text-tools;
        world text-tools {
            include oxide:plugin/plugin@1.4.0;
            include oxide:plugin/inspector@1.4.0;
            include oxide:plugin/actions@1.4.0;
        }
    ",
    path: "../../wit",
    world: "local:text-tools/text-tools",
    generate_all,
});

use oxide::plugin::host;
use oxide::plugin::types::{ActionPlace, Caret, Edit, FileEdit, Fix, GivenFile, Severity};

struct TextTools;

/// A TODO or FIXME comment: the problem's range, its message, and the
/// line to remove when the comment is all of it (else no fix: where a
/// comment starts mid-line can't be told without the language, as in
/// `i--; // TODO` or `"http://x"`), and only where the file's type makes
/// its marker a comment ([`markers`]).
///
/// Without a syntax tree it can't tell a comment-like line inside a
/// multi-line string (`r#"…"#`) from a comment, and offers the fix there
/// too.
struct Todo {
    start: usize,
    end: usize,
    message: String,
    remove: Option<(usize, usize)>,
}

/// The comment markers of a file's type, by its name or extension: none
/// for a type it doesn't know (Markdown's `#` is a heading), so no line is
/// removed there.
fn markers(path: &str) -> &'static [&'static str] {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" | "dockerfile" | "containerfile" | "justfile"
        | ".gitignore" | ".dockerignore" | ".env" | ".editorconfig" | "build"
        | "workspace" | "gemfile" | "rakefile" | "pipfile" => return &["#"],
        _ => {}
    }
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    match ext {
        "rs" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "m" | "mm" | "java" | "kt"
        | "kts" | "groovy" | "gradle" | "scala" | "go" | "swift" | "cs" | "js" | "jsx" | "mjs"
        | "cjs" | "ts" | "tsx" | "mts" | "cts" | "dart" | "zig" | "proto" | "wgsl" | "glsl"
        | "vert" | "frag" | "metal" | "scss" | "less" | "jsonc" | "wit" => {
            &["//", "/*"]
        }
        "php" => &["//", "/*", "#"],
        "css" => &["/*"],
        "py" | "pyi" | "sh" | "bash" | "zsh" | "fish" | "rb" | "pl" | "pm" | "r" | "toml"
        | "yaml" | "yml" | "nix" | "tf" | "hcl" | "mk" | "cmake" | "ps1" | "psm1" | "conf"
        | "cfg" | "properties" | "bzl" | "star" | "just" | "jl" | "ex" | "exs" | "nim"
        | "gitignore" | "env" | "dockerfile" | "graphql" | "gql" | "graphqls" => &["#"],
        "ini" => &[";", "#"],
        "sql" | "lua" | "hs" | "elm" | "ada" => &["--"],
        "lisp" | "el" | "clj" | "cljs" | "scm" | "asm" | "s" => &[";"],
        "html" | "htm" | "xml" | "svg" | "vue" | "svelte" | "astro" | "md" | "markdown"
        | "xhtml" | "plist" => &["<!--"],
        _ => &[],
    }
}

fn todos(path: &str, text: &str) -> Vec<Todo> {
    let markers = markers(path);
    if text.contains("__OXIDE_SPIN__") {
        host::log("spinning (a test of the host's deadline)");
        #[allow(clippy::empty_loop)]
        loop {}
    }
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        // `;` (Lisp's, INI's) only starting a line: elsewhere it ends a
        // statement.
        let semicolon = line.trim_start().starts_with(';');
        let comment = ["//", "#", "--", "/*", "<!--"]
            .iter()
            .filter_map(|m| line.find(m))
            .chain(semicolon.then(|| line.find(';')).flatten())
            .min();
        if let Some(c) = comment {
            for word in ["TODO", "FIXME"] {
                if let Some(i) = line[c..].find(word) {
                    let start = at + c + i;
                    let end = at + line.trim_end().len();
                    // The whole line, if the comment is all of it: it starts
                    // the line, and a block comment ends on it with nothing
                    // after.
                    let rest = &line[c..];
                    let closes = |open: &str, close: &str| {
                        rest[open.len()..]
                            .find(close)
                            .is_some_and(|e| rest[open.len() + e + close.len()..].trim().is_empty())
                    };
                    // Only the marker before the word: `#include // TODO`
                    // or `--count; // TODO` starts with a marker but isn't
                    // a comment line.
                    let marker = ["<!--", "//", "/*", "--", "#", ";"]
                        .into_iter()
                        .find(|m| rest.starts_with(m))
                        .unwrap_or_default();
                    let lead = rest.get(marker.len()..i).map(|l| {
                        l.trim_matches(|ch: char| {
                            ch.is_whitespace() || ch == ':' || ch == '-' || ch == '*'
                        })
                    });
                    let whole = line[..c].trim().is_empty()
                        && !marker.is_empty()
                        && markers.contains(&marker)
                        && lead.is_some_and(str::is_empty)
                        && if rest.starts_with("/*") {
                            closes("/*", "*/")
                        } else if rest.starts_with("<!--") {
                            closes("<!--", "-->")
                        } else {
                            true
                        };
                    let remove = whole.then_some((at, at + line.len()));
                    out.push(Todo {
                        start,
                        end: end.max(start + word.len()),
                        message: line[c + i..].trim().to_string(),
                        remove,
                    });
                    break;
                }
            }
        }
        at += line.len();
    }
    out
}

impl Guest for TextTools {
    fn inspect(inspection: String, path: String, text: String) -> Vec<Problem> {
        if inspection != "todo" {
            return Vec::new();
        }
        todos(&path, &text)
            .into_iter()
            .map(|t| Problem {
                start: t.start as u32,
                end: t.end as u32,
                severity: Severity::WeakWarning,
                message: t.message,
            })
            .collect()
    }

    fn inspect_file(inspection: String, context: InspectContext) -> Vec<Finding> {
        if inspection != "todo" {
            return Vec::new();
        }
        todos(&context.path, &context.text)
            .into_iter()
            .map(|t| Finding {
                start: t.start as u32,
                end: t.end as u32,
                message: t.message,
                fixes: t
                    .remove
                    .map(|(start, end)| Fix {
                        title: "Remove the comment".to_string(),
                        edits: vec![Edit {
                            start: start as u32,
                            end: end as u32,
                            text: String::new(),
                        }],
                    })
                    .into_iter()
                    .collect(),
            })
            .collect()
    }

    fn run_action(action: String, context: ActionContext) -> Result<ActionResult, String> {
        let caret = Caret {
            offset: context.selection_end,
            start: context.selection_start,
            end: context.selection_end,
        };
        let (edits, message) = line_action(&action, &context.text, &[caret])?;
        Ok(ActionResult { edits, message })
    }

    fn update_action(action: String, event: ActionEvent) -> Presentation {
        let shown = Presentation {
            enabled: true,
            visible: true,
            title: None,
        };
        match action.as_str() {
            // Only where there's whitespace to trim; in the Project view,
            // only for text files, saying how many.
            "trim-trailing-whitespace" => {
                let files = trim_targets(&event);
                let dirty = files
                    .iter()
                    .filter(|f| f.text.as_deref().is_some_and(|t| !trims(t).is_empty()))
                    .count();
                let title = (event.place == ActionPlace::ProjectViewPopup && files.len() > 1)
                    .then(|| format!("Trim Trailing Whitespace in {} Files", files.len()));
                Presentation {
                    enabled: dirty > 0,
                    visible: !files.is_empty(),
                    title,
                }
            }
            _ => shown,
        }
    }

    fn perform_action(action: String, event: ActionEvent) -> Result<ActionOutcome, String> {
        match action.as_str() {
            "sort-lines" | "remove-duplicate-lines" => {
                let file = event.file.as_ref().ok_or("no file is open")?;
                let text = file.text.as_deref().ok_or("the file isn't text")?;
                let (edits, message) = line_action(&action, text, &event.carets)?;
                Ok(ActionOutcome {
                    edits: vec![FileEdit {
                        path: file.path.clone(),
                        edits,
                    }],
                    created: Vec::new(),
                    carets: None,
                    message,
                })
            }
            "trim-trailing-whitespace" => {
                let mut edits = Vec::new();
                let mut lines = 0;
                for f in trim_targets(&event) {
                    let found = trims(f.text.as_deref().unwrap_or_default());
                    lines += found.len();
                    if !found.is_empty() {
                        edits.push(FileEdit {
                            path: f.path.clone(),
                            edits: found,
                        });
                    }
                }
                let files = edits.len();
                Ok(ActionOutcome {
                    edits,
                    created: Vec::new(),
                    carets: None,
                    message: Some(match (lines, files) {
                        (0, _) => "No trailing whitespace".to_string(),
                        (1, _) => "Trimmed 1 line".to_string(),
                        (n, 1) => format!("Trimmed {n} lines"),
                        (n, f) => format!("Trimmed {n} lines in {f} files"),
                    }),
                })
            }
            "lorem-ipsum" => {
                let file = event.file.as_ref().ok_or("no file is open")?;
                // Each caret's selection replaced, the caret after it; the
                // carets afterwards are in the new text, in the order given
                // (the first is the primary one).
                let mut order: Vec<usize> = (0..event.carets.len()).collect();
                order.sort_by_key(|&i| event.carets[i].start);
                let mut edits = Vec::new();
                let mut after = event.carets.clone();
                let mut shift: i64 = 0;
                for i in order {
                    let c = &event.carets[i];
                    edits.push(Edit {
                        start: c.start,
                        end: c.end,
                        text: LOREM.to_string(),
                    });
                    let at = (c.start as i64 + shift) as u32 + LOREM.len() as u32;
                    after[i] = Caret {
                        offset: at,
                        start: at,
                        end: at,
                    };
                    shift += LOREM.len() as i64 - (c.end - c.start) as i64;
                }
                Ok(ActionOutcome {
                    edits: vec![FileEdit {
                        path: file.path.clone(),
                        edits,
                    }],
                    created: Vec::new(),
                    carets: Some(after),
                    message: None,
                })
            }
            other => Err(format!("Text Tools has no action {other:?}")),
        }
    }
}

const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit.";

/// The files Trim Trailing Whitespace works on: the Project view's
/// selected text files there, else the editor's.
fn trim_targets(event: &ActionEvent) -> Vec<&GivenFile> {
    let from = if event.place == ActionPlace::ProjectViewPopup {
        event.selected.iter().collect::<Vec<_>>()
    } else {
        event.file.iter().collect()
    };
    from.into_iter().filter(|f| f.text.is_some()).collect()
}

/// Deletions of each line's trailing spaces and tabs.
fn trims(text: &str) -> Vec<Edit> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let body = body.strip_suffix('\r').unwrap_or(body);
        let kept = body.trim_end_matches([' ', '\t']).len();
        if kept < body.len() {
            out.push(Edit {
                start: (at + kept) as u32,
                end: (at + body.len()) as u32,
                text: String::new(),
            });
        }
        at += line.len();
    }
    out
}

/// Sort Lines or Remove Duplicate Lines on the whole lines each caret's
/// selection touches (all of them for one caret without a selection):
/// the edits and a message.
fn line_action(
    action: &str,
    text: &str,
    carets: &[Caret],
) -> Result<(Vec<Edit>, Option<String>), String> {
    let mut blocks: Vec<(usize, usize)> = carets
        .iter()
        .map(|c| {
            let (a, b) = (c.start as usize, c.end as usize);
            if a == b && carets.len() == 1 {
                return (0, text.len());
            }
            let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
            let end = if b > a && text[..b].ends_with('\n') {
                b
            } else {
                text[b..].find('\n').map_or(text.len(), |i| b + i + 1)
            };
            (start, end)
        })
        .collect();
    // Carets on the same lines make one block.
    blocks.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in blocks {
        match merged.last_mut() {
            Some(last) if s < last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    let mut edits = Vec::new();
    let mut removed = 0;
    for (start, end) in merged {
        let block = &text[start..end];
        let newline = block.ends_with('\n');
        let mut lines: Vec<&str> = block.lines().collect();
        let before = lines.len();
        match action {
            "sort-lines" => lines.sort_unstable(),
            "remove-duplicate-lines" => {
                let mut seen = std::collections::HashSet::new();
                lines.retain(|l| seen.insert(*l));
                removed += before - lines.len();
            }
            other => return Err(format!("Text Tools has no action {other:?}")),
        }
        let mut replaced = lines.join("\n");
        if newline {
            replaced.push('\n');
        }
        if replaced != block {
            edits.push(Edit {
                start: start as u32,
                end: end as u32,
                text: replaced,
            });
        }
    }
    let message = (action == "remove-duplicate-lines").then(|| match removed {
        0 => "No duplicate lines".to_string(),
        1 => "Removed 1 duplicate line".to_string(),
        n => format!("Removed {n} duplicate lines"),
    });
    Ok((edits, message))
}

export!(TextTools);
