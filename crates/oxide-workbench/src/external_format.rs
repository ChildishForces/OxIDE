//! Formatters profiles run (D-1075): a [`crate::profile::Formatter`]'s
//! command on a file's text, off the UI thread, its output turned into the
//! edits that make the text it, as a language server's formatting answers
//! (so Reformat Code and formatting on save apply them the same way: one
//! undo step, the caret kept).

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use oxide_ui::Waker;
use oxide_ui::kit::WidgetId;

use crate::profile::FormatCommand;

/// What a formatting was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Reformat Code: its answer in `format_result`, said if it fails.
    Reformat,
    /// Formatting on save, or Reformat File: in `save_format_result`.
    Save,
}

/// A formatting finished: the editor, the text version it ran on, what it
/// was for, the text it was given, and its output or why it failed.
pub(crate) struct Finished {
    pub editor: WidgetId,
    pub version: u64,
    pub purpose: Purpose,
    pub old: String,
    pub result: Result<String, String>,
}

struct Running {
    editor: WidgetId,
    version: u64,
    purpose: Purpose,
    old: String,
    rx: Receiver<Result<String, String>>,
}

/// The formattings under way.
#[derive(Default)]
pub(crate) struct ExternalFormat {
    running: Vec<Running>,
}

impl ExternalFormat {
    /// Run `command` on `text` (`editor`'s, at `version`), waking `waker`
    /// when it's done.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        command: FormatCommand,
        env: Vec<(String, String)>,
        editor: WidgetId,
        version: u64,
        text: String,
        purpose: Purpose,
        waker: Option<Waker>,
    ) {
        // A newer one for the same editor replaces it.
        self.running.retain(|r| r.editor != editor);
        let (tx, rx) = channel();
        let input = text.clone();
        let _ = std::thread::Builder::new()
            .name("external-format".into())
            .spawn(move || {
                let _ = tx.send(run(&command, &env, &input));
                if let Some(w) = waker {
                    w.wake();
                }
            });
        self.running.push(Running {
            editor,
            version,
            purpose,
            old: text,
            rx,
        });
    }

    /// Those finished since last asked.
    pub fn poll(&mut self) -> Vec<Finished> {
        let mut done = Vec::new();
        self.running.retain(|r| match r.rx.try_recv() {
            Ok(result) => {
                done.push(Finished {
                    editor: r.editor,
                    version: r.version,
                    purpose: r.purpose,
                    old: r.old.clone(),
                    result,
                });
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                done.push(Finished {
                    editor: r.editor,
                    version: r.version,
                    purpose: r.purpose,
                    old: r.old.clone(),
                    result: Err("the formatter stopped".into()),
                });
                false
            }
        });
        done
    }
}

/// `command` with `input` on its standard input: its standard output, or
/// why not (its first line of errors).
fn run(command: &FormatCommand, env: &[(String, String)], input: &str) -> Result<String, String> {
    let name = std::path::Path::new(&command.program)
        .file_name()
        .map_or_else(
            || command.program.clone(),
            |n| n.to_string_lossy().into_owned(),
        );
    let mut child = Command::new(&command.program)
        .args(&command.args)
        .current_dir(&command.dir)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("{name} isn't installed"),
            _ => format!("Couldn't run {name}: {e}"),
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        // Written while it reads (a large file would fill the pipe), on
        // this thread: its output is read after.
        let input = input.to_string();
        std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Couldn't run {name}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("it failed");
        return Err(format!("{name} couldn't format this file: {first}"));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{name} wrote text that isn't UTF-8"))
}

/// The edits that make `old` into `new`, line by line where they differ,
/// as a language server's formatting gives them (UTF-16 positions).
pub(crate) fn edits(old: &str, new: &str) -> Vec<(oxide_lsp::Range, String)> {
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();
    // Where line `i` of `old` starts; past the last, the text's end.
    let position = |i: usize| -> oxide_lsp::Position {
        if i < old_lines.len() || old.ends_with('\n') || old_lines.is_empty() {
            return oxide_lsp::Position {
                line: i as u32,
                character: 0,
            };
        }
        // The end of a last line with no line break after it.
        let last = old_lines[old_lines.len() - 1];
        oxide_lsp::Position {
            line: (old_lines.len() - 1) as u32,
            character: last.encode_utf16().count() as u32,
        }
    };
    oxide_git::line_changes(old, new)
        .into_iter()
        .map(|c| {
            let text: String = new_lines
                [c.new.start.min(new_lines.len())..c.new.end.min(new_lines.len())]
                .concat();
            (
                oxide_lsp::Range {
                    start: position(c.old.start),
                    end: position(c.old.end),
                },
                text,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The edits applied to `old` (line, UTF-16 column positions; ASCII
    /// here, so columns are bytes).
    fn apply(old: &str, edits: &[(oxide_lsp::Range, String)]) -> String {
        let offset = |p: &oxide_lsp::Position| {
            let mut at = 0;
            for (i, l) in old.split_inclusive('\n').enumerate() {
                if i == p.line as usize {
                    return at + p.character as usize;
                }
                at += l.len();
            }
            at + p.character as usize
        };
        let mut out = old.to_string();
        for (r, t) in edits.iter().rev() {
            out.replace_range(offset(&r.start)..offset(&r.end), t);
        }
        out
    }

    #[test]
    fn edits_make_the_old_text_the_new_one() {
        for (old, new) in [
            ("fn a(){1}\nfn b() {}\n", "fn a() {\n    1\n}\nfn b() {}\n"),
            ("a\nb\nc", "a\nB\nc\n"),
            ("a\nb\n", "a\n"),
            ("", "fn main() {}\n"),
            ("x", "y"),
            ("same\n", "same\n"),
        ] {
            let e = edits(old, new);
            assert_eq!(apply(old, &e), new, "{old:?} → {new:?}");
        }
        assert!(edits("same\n", "same\n").is_empty());
        // Only what changed: one line, not the whole file.
        let e = edits("a\nb\nc\n", "a\nB\nc\n");
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0.start.line, 1);
        assert_eq!(e[0].1, "B\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_command_formats_its_input_or_says_why_not() {
        let cmd = |program: &str, args: &[&str]| FormatCommand {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            dir: std::env::temp_dir(),
        };
        assert_eq!(
            run(&cmd("tr", &["a-z", "A-Z"]), &[], "fn a() {}\n"),
            Ok("FN A() {}\n".into())
        );
        let e = run(
            &cmd("sh", &["-c", "echo 'error: expected item' >&2; exit 1"]),
            &[],
            "x",
        )
        .unwrap_err();
        assert_eq!(e, "sh couldn't format this file: error: expected item");
        let e = run(&cmd("no-such-formatter-oxide", &[]), &[], "x").unwrap_err();
        assert_eq!(e, "no-such-formatter-oxide isn't installed");
    }
}
