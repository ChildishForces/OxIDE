//! Running commands from Markdown (D-678), as IntelliJ's: a ▶ beside
//! each command in a shell code block (and on the block's fence, for all
//! of them), run in the document's folder or the project's, through the
//! user's shell, as a **Shell Command** configuration.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{CWD, ConfigField, ConfigType, FieldKind, Values, folder};
use oxide_workbench::settings::{SettingDef, Settings};

/// Detect commands that can be run right from Markdown files.
const DETECT: &str = "markdown.run.detect";
/// Run commands from: the file's folder or the project's.
const FROM: &str = "markdown.run.from";

/// The settings as last seen (`observe`), by project (D-687): a runnable
/// or configuration is made without them, so they're kept here, each
/// window's project with its own.
static OBSERVED: Mutex<Vec<(Option<PathBuf>, Observed)>> = Mutex::new(Vec::new());

/// The two settings commands need.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Observed {
    detect: bool,
    from_project: bool,
}

/// The settings for a file: its project's (the deepest root holding it),
/// else those seen without a project, else the defaults.
fn observed(file: &Path) -> Observed {
    let list = OBSERVED.lock().unwrap_or_else(|e| e.into_inner());
    list.iter()
        .filter(|(root, _)| root.as_deref().is_some_and(|r| file.starts_with(r)))
        .max_by_key(|(root, _)| root.as_ref().map_or(0, |r| r.components().count()))
        .or_else(|| list.iter().find(|(root, _)| root.is_none()))
        .map_or(
            Observed {
                detect: true,
                from_project: false,
            },
            |(_, o)| *o,
        )
}

pub fn settings(page: &'static str) -> Vec<SettingDef> {
    vec![
        SettingDef::bool(DETECT, "Detect commands that can be run right from Markdown files", page, true)
            .help("A ▶ beside each command in a shell code block (`sh`, `bash`, `zsh`, `shell`, `console`), and on the block's first line for all of them."),
        SettingDef::choice(
            FROM,
            "Run commands from",
            page,
            &[("file", "Markdown file parent directory"), ("project", "Project directory")],
            "file",
        )
        .help("The folder a command from a Markdown file runs in."),
    ]
}

/// Keep the settings a runnable and its configuration are made with.
pub fn observe(s: &Settings) {
    let o = Observed {
        detect: s.bool(DETECT),
        from_project: s.text(FROM) == "project",
    };
    let root = s.root().map(Path::to_path_buf);
    let mut list = OBSERVED.lock().unwrap_or_else(|e| e.into_inner());
    match list.iter_mut().find(|(r, _)| *r == root) {
        Some(e) => e.1 = o,
        None => list.push((root, o)),
    }
}

/// Code block languages whose lines are commands.
const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "shell",
    "console",
    "shell-session",
    "fish",
    "ksh",
];

/// The commands in a document's shell code blocks: one per command
/// (lines ending in `\` joined), and the whole block on its fence.
pub fn runnables(path: &Path, text: &str) -> Vec<Runnable> {
    if !observed(path).detect {
        return Vec::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        let fence = if t.starts_with("```") {
            "```"
        } else if t.starts_with("~~~") {
            "~~~"
        } else {
            i += 1;
            continue;
        };
        let info = t
            .trim_start_matches(fence.chars().next().unwrap_or('`'))
            .trim();
        let lang = info
            .split([' ', ',', '{'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let open = i;
        let mut end = i + 1;
        while end < lines.len() && !lines[end].trim_start().starts_with(fence) {
            end += 1;
        }
        if SHELLS.contains(&lang.as_str()) {
            let console = lang == "console" || lang == "shell-session";
            let mut cmds: Vec<(usize, String)> = Vec::new();
            let mut l = open + 1;
            while l < end {
                let raw = lines[l].trim();
                let line = if console {
                    match raw.strip_prefix("$ ").or_else(|| raw.strip_prefix("% ")) {
                        Some(c) => c,
                        None => {
                            l += 1;
                            continue;
                        }
                    }
                } else {
                    raw.strip_prefix("$ ").unwrap_or(raw)
                };
                if line.is_empty() || line.starts_with('#') {
                    l += 1;
                    continue;
                }
                let first = l;
                let mut cmd = line.to_string();
                while cmd.ends_with('\\') && l + 1 < end {
                    l += 1;
                    cmd.pop();
                    cmd.truncate(cmd.trim_end().len());
                    cmd.push(' ');
                    cmd.push_str(lines[l].trim());
                }
                // As written: spaces inside quotes matter (D-687).
                cmds.push((first, cmd.trim().to_string()));
                l += 1;
            }
            if cmds.len() > 1 {
                out.push(Runnable {
                    line: open,
                    kind: RunnableKind::Command {
                        command: cmds
                            .iter()
                            .map(|(_, c)| c.as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    },
                });
            }
            for (line, command) in cmds {
                out.push(Runnable {
                    line,
                    kind: RunnableKind::Command { command },
                });
            }
        }
        i = end + 1;
    }
    out
}

const COMMAND: &str = "command";

/// The Shell Command configuration type: a command line, run by the
/// user's shell.
pub fn command_type() -> ConfigType {
    ConfigType {
        id: "shell-command",
        name: "Shell Command",
        icon: None,
        fields: vec![
            ConfigField {
                key: COMMAND,
                title: "Command",
                kind: FieldKind::Text,
                default: "",
                placeholder: "make build",
                help: "Run by your shell; one command a line runs them in turn",
            },
            ConfigField {
                key: CWD,
                title: "Working directory",
                kind: FieldKind::Text,
                default: "",
                placeholder: "Project root",
                help: "",
            },
        ],
        command: Box::new(command),
        debug: None,
        runnables: Some((
            "markdown",
            Box::new(|file, r| {
                let RunnableKind::Command { command } = &r.kind else {
                    return None;
                };
                let dir = if observed(file).from_project {
                    String::new()
                } else {
                    file.parent()?.to_string_lossy().into_owned()
                };
                let first = command.lines().next().unwrap_or("");
                let mut name: String = first.chars().take(40).collect();
                if first.chars().count() > 40 || command.lines().count() > 1 {
                    name.push('…');
                }
                Some((
                    name,
                    Values::from([
                        (COMMAND.to_string(), command.clone()),
                        (CWD.to_string(), dir),
                    ]),
                ))
            }),
        )),
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

/// The user's shell, and its argument to run a command line.
fn shell() -> (String, &'static str) {
    if cfg!(windows) {
        ("cmd".into(), "/C")
    } else {
        (
            std::env::var("SHELL")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "/bin/sh".into()),
            "-c",
        )
    }
}

/// Whether `shell` (a path) is a POSIX shell, one that knows `set -e`.
fn posix(shell: &str) -> bool {
    let name = Path::new(shell)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    ["sh", "bash", "zsh", "ksh", "dash", "ash", "mksh", "yash"].contains(&name)
}

fn command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let cmd = v.get(COMMAND).map(|s| s.trim()).unwrap_or("");
    if cmd.is_empty() {
        return Err("No command to run".into());
    }
    let (mut program, flag) = shell();
    // One a line: in turn, stopping at the first that fails. That's
    // `set -e`, which only POSIX shells know: under another (fish, csh)
    // the lines run in `/bin/sh` (D-687).
    let joined = if !cmd.contains('\n') {
        cmd.to_string()
    } else if cfg!(windows) {
        cmd.lines().collect::<Vec<_>>().join(" && ")
    } else {
        if !posix(&program) {
            program = "/bin/sh".into();
        }
        format!("set -e\n{cmd}")
    };
    Ok(RunConfig {
        name: cmd.lines().next().unwrap_or("").to_string(),
        program,
        args: vec![flag.to_string(), joined],
        cwd: folder(root, v.get(CWD)),
        env: Vec::new(),
        terminal: false,
        input: None,
        task: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_commands_in_shell_blocks() {
        defaults_for_p();
        let text = "# Build\n\n```sh\n# comment\ncargo build \\\n  --release\n$ cargo test\n```\n\n```console\n$ ls\noutput\n```\n\n```rust\nfn main() {}\n```\n";
        let r = runnables(Path::new("/p/README.md"), text);
        let got: Vec<(usize, String)> = r
            .into_iter()
            .map(|r| match r.kind {
                RunnableKind::Command { command } => (r.line, command),
                _ => panic!(),
            })
            .collect();
        assert_eq!(
            got,
            [
                (2, "cargo build --release\ncargo test".to_string()),
                (4, "cargo build --release".to_string()),
                (6, "cargo test".to_string()),
                (10, "ls".to_string()),
            ]
        );
    }

    /// Commands are kept as written, the settings are each project's,
    /// and several lines run under a POSIX shell (D-687).
    #[test]
    fn commands_settings_and_shells() {
        let text = "```sh\necho \"a  b\"   'c   d'\n```\n";
        defaults_for_p();
        let r = runnables(Path::new("/p/a.md"), text);
        assert!(
            matches!(&r[0].kind, RunnableKind::Command { command } if command == "echo \"a  b\"   'c   d'")
        );
        // Two projects' settings, each kept for its files.
        let dir = std::env::temp_dir().join(format!("oxide-md-run-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        let mut s = Settings::new(settings("Markdown"));
        s.set_root(Some(a.clone()));
        s.set(
            DETECT,
            Some(serde_json::json!(false)),
            oxide_workbench::settings::Scope::Global,
        );
        observe(&s);
        let mut s = Settings::new(settings("Markdown"));
        s.set_root(Some(b.clone()));
        observe(&s);
        assert!(runnables(&a.join("x.md"), text).is_empty());
        assert_eq!(runnables(&b.join("x.md"), text).len(), 1);
        assert!(
            posix("/bin/zsh") && posix("/usr/local/bin/bash") && !posix("/opt/homebrew/bin/fish")
        );
        assert!(!posix("/bin/csh") && !posix("/usr/bin/nu"));
    }

    /// `/p`'s settings: the defaults, whatever other tests observed.
    fn defaults_for_p() {
        let mut s = Settings::new(settings("Markdown"));
        s.set_root(Some(PathBuf::from("/p")));
        observe(&s);
    }

    #[test]
    fn configurations() {
        defaults_for_p();
        let t = command_type();
        let (_, from) = t.runnables.as_ref().unwrap();
        let r = Runnable {
            line: 3,
            kind: RunnableKind::Command {
                command: "make all".into(),
            },
        };
        let (name, v) = from(Path::new("/p/docs/a.md"), &r).unwrap();
        assert_eq!(name, "make all");
        assert_eq!(v[CWD], "/p/docs");
        let c = (t.command)(Path::new("/p"), &v).unwrap();
        assert_eq!(c.cwd, Path::new("/p/docs"));
        assert!(c.args.last().unwrap().ends_with("make all"));
    }
}
