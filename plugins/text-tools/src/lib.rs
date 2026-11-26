//! Text Tools, an example OxIDE plugin with code (ADR 0018):
//!
//! - inspection `todo`: `TODO` and `FIXME` in comments, as weak warnings
//!   (any file);
//! - action `sort-lines`: sort the lines the selection touches (all of
//!   them with only a caret);
//! - action `remove-duplicate-lines`: drop repeated lines from the same.
//!
//! For the host's tests, a text containing `__OXIDE_SPIN__` makes
//! `inspect` loop forever: the host must stop it, not hang.

wit_bindgen::generate!({
    world: "plugin",
    path: "../../wit",
});

use oxide::plugin::host;
use oxide::plugin::types::{Edit, Severity};

struct TextTools;

impl Guest for TextTools {
    fn inspect(inspection: String, _path: String, text: String) -> Vec<Problem> {
        if inspection != "todo" {
            return Vec::new();
        }
        if text.contains("__OXIDE_SPIN__") {
            host::log("spinning (a test of the host's deadline)");
            #[allow(clippy::empty_loop)]
            loop {}
        }
        let mut out = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let comment = ["//", "#", "--", "/*", "<!--", ";"]
                .iter()
                .filter_map(|m| line.find(m))
                .min();
            if let Some(c) = comment {
                for word in ["TODO", "FIXME"] {
                    if let Some(i) = line[c..].find(word) {
                        let start = at + c + i;
                        let end = at + line.trim_end().len();
                        out.push(Problem {
                            start: start as u32,
                            end: end.max(start + word.len()) as u32,
                            severity: Severity::WeakWarning,
                            message: line[c + i..].trim().to_string(),
                        });
                        break;
                    }
                }
            }
            at += line.len();
        }
        out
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
