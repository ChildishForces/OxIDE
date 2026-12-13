//! Text Tools, an example OxIDE plugin with code (ADR 0018):
//!
//! - inspection `todo`: `TODO` and `FIXME` in comments, as weak warnings
//!   (any file), with a quick fix that removes the comment where the
//!   file's type says its marker starts a comment (the world `inspector`,
//!   1.3);
//! - action `sort-lines`: sort the lines the selection touches (all of
//!   them with only a caret);
//! - action `remove-duplicate-lines`: drop repeated lines from the same.
//!
//! For the host's tests, a text containing `__OXIDE_SPIN__` makes an
//! inspection loop forever: the host must stop it, not hang.

// Both worlds: `plugin` for the actions (and `inspect`, which a host
// before 1.3 calls), `inspector` for inspections with fixes.
wit_bindgen::generate!({
    inline: "
        package local:text-tools;
        world text-tools {
            include oxide:plugin/plugin@1.3.0;
            include oxide:plugin/inspector@1.3.0;
        }
    ",
    path: "../../wit",
    world: "local:text-tools/text-tools",
    generate_all,
});

use oxide::plugin::host;
use oxide::plugin::types::{Edit, Fix, Severity};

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
        let text = &context.text;
        let (a, b) = (
            context.selection_start as usize,
            context.selection_end as usize,
        );
        // The whole lines the selection touches; all of them for a caret.
        let (start, end) = if a == b {
            (0, text.len())
        } else {
            let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
            let end = if b > a && text[..b].ends_with('\n') {
                b
            } else {
                text[b..].find('\n').map_or(text.len(), |i| b + i + 1)
            };
            (start, end)
        };
        let block = &text[start..end];
        let newline = block.ends_with('\n');
        let mut lines: Vec<&str> = block.lines().collect();
        let before = lines.len();
        let message = match action.as_str() {
            "sort-lines" => {
                lines.sort_unstable();
                None
            }
            "remove-duplicate-lines" => {
                let mut seen = std::collections::HashSet::new();
                lines.retain(|l| seen.insert(*l));
                Some(match before - lines.len() {
                    0 => "No duplicate lines".to_string(),
                    1 => "Removed 1 duplicate line".to_string(),
                    n => format!("Removed {n} duplicate lines"),
                })
            }
            other => return Err(format!("Text Tools has no action {other:?}")),
        };
        let mut replaced = lines.join("\n");
        if newline {
            replaced.push('\n');
        }
        let edits = if replaced == block {
            Vec::new()
        } else {
            vec![Edit {
                start: start as u32,
                end: end as u32,
                text: replaced,
            }]
        };
        Ok(ActionResult { edits, message })
    }
}

export!(TextTools);
