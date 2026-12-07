//! Reformat Cargo Project with Rustfmt (D-593), RustRover's: `cargo fmt
//! --all` in the project, with the Rust page's extra rustfmt arguments,
//! its command and output in the Build window. Editors show the files
//! again as they change on disk.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::profile::{
    BackgroundTask, BuildEvent, OutputKind, TaskProgress, run_cancellable,
};
use oxide_workbench::settings::Settings;

/// Code ▸ Reformat Cargo Project with Rustfmt.
pub const FMT: Action = Action::new("cargo.fmt");
/// Stop it (the Build window's Stop).
pub const FMT_STOP: Action = Action::new("cargo.fmtStop");

/// `cargo fmt`'s arguments: every package, then `--` and rustfmt's own
/// (the Rust page's extra arguments) if any.
pub fn args(extra: &str) -> Vec<String> {
    let mut a = vec!["fmt".to_string(), "--all".to_string()];
    let extra: Vec<String> = extra.split_whitespace().map(str::to_string).collect();
    if !extra.is_empty() {
        a.push("--".into());
        a.extend(extra);
    }
    a
}

pub struct CargoFmt {
    root: PathBuf,
    extra: String,
    rx: Option<Receiver<BuildEvent>>,
    events: Vec<BuildEvent>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The project's environment variables (D-751).
    env: Vec<(String, String)>,
}

impl CargoFmt {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            extra: String::new(),
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
            env: Vec::new(),
        }
    }

    fn spawn(&mut self, waker: Waker) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let cancel: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        let root = self.root.clone();
        let args = args(&self.extra);
        let env = self.env.clone();
        std::thread::Builder::new()
            .name("cargo-fmt".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(e);
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Format".into(),
                    title: "Reformat with Rustfmt".into(),
                    rerun: Some(FMT),
                    stop: Some(FMT_STOP),
                });
                send(BuildEvent::Step {
                    id: 1,
                    title: "cargo fmt".into(),
                });
                send(BuildEvent::Output {
                    text: format!("cargo {}\n", args.join(" ")),
                    kind: OutputKind::Command,
                });
                let t = Instant::now();
                let out = run_cancellable(
                    std::process::Command::new("cargo")
                        .args(&args)
                        .envs(env)
                        .current_dir(&root),
                    &cancel,
                );
                let (ok, message) = match &out {
                    Ok(o) => {
                        for (bytes, kind) in
                            [(&o.stdout, OutputKind::Out), (&o.stderr, OutputKind::Err)]
                        {
                            let text = String::from_utf8_lossy(bytes);
                            if !text.is_empty() {
                                send(BuildEvent::Output {
                                    text: text.into_owned(),
                                    kind,
                                });
                            }
                        }
                        let ok = o.status.success();
                        (
                            ok,
                            (!ok).then(|| "rustfmt couldn't format every file".to_string()),
                        )
                    }
                    Err(e) => (false, Some(format!("can't run cargo: {e}"))),
                };
                send(BuildEvent::StepDone {
                    id: 1,
                    ok,
                    ms: t.elapsed().as_secs_f32() * 1000.0,
                });
                send(BuildEvent::Finished { ok, message });
            })
            .expect("spawn cargo-fmt");
        self.rx = Some(rx);
    }
}

impl BackgroundTask for CargoFmt {
    fn start(&mut self, _waker: Waker) {}

    fn poll(&mut self, _tree: &mut WidgetTree) -> Option<String> {
        let mut done = false;
        while let Some(e) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            done |= matches!(e, BuildEvent::Finished { .. });
            self.events.push(e);
        }
        if done {
            self.rx = None;
        }
        None
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        None
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.extra = super::code_style::rustfmt_extra(settings).join(" ");
        self.env = oxide_workbench::settings::project_env(settings);
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action == FMT {
            self.spawn(waker.clone());
            return true;
        }
        if *action == FMT_STOP {
            self.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return self.rx.is_some();
        }
        false
    }
}

/// Run rustfmt before a commit (D-652), intellij-rust's
/// `RustfmtCheckinFactory`: each Rust file being committed formatted in
/// place by `rustfmt`, with its package's edition and the Rust page's
/// extra arguments; the first failure stops it and asks whether to commit
/// anyway.
pub fn commit_check() -> oxide_workbench::profile::CommitCheck {
    oxide_workbench::profile::CommitCheck {
        title: "Run rustfmt",
        setting: "rust.commit.rustfmt",
        prepare: std::rc::Rc::new(|settings: &Settings, _root: &std::path::Path| {
            let extra = super::code_style::rustfmt_extra(settings);
            Box::new(move |files: &[PathBuf]| rustfmt_files(files, &extra))
        }),
    }
}

/// Reformat Code and formatting on save with rustfmt itself (D-1075),
/// with the package's edition and the Code Style's options, where Rust
/// Glancer serves: its formatting runs rustfmt without them.
/// rust-analyzer's takes them, so with it this gives nothing.
pub fn formatter() -> oxide_workbench::profile::Formatter {
    oxide_workbench::profile::Formatter {
        extensions: vec!["rs"],
        command: std::rc::Rc::new(|settings: &Settings, file: &std::path::Path| {
            if crate::server::analyzer_chosen(settings) {
                return None;
            }
            Some(stdin_command(settings, file))
        }),
    }
}

/// rustfmt on its standard input, for `file`: its package's edition (2021
/// outside one), the Code Style's options, run in the package's folder so
/// it finds the project's `rustfmt.toml`.
fn stdin_command(
    settings: &Settings,
    file: &std::path::Path,
) -> oxide_workbench::profile::FormatCommand {
    let package = crate::refactor::model::package_of(file);
    let edition = package
        .as_deref()
        .map_or(2021, crate::refactor::model::package_edition);
    let dir = package
        .or_else(|| file.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let mut args = vec!["--edition".to_string(), edition.to_string()];
    args.extend(super::code_style::rustfmt_extra(settings));
    oxide_workbench::profile::FormatCommand {
        program: "rustfmt".into(),
        args,
        dir,
    }
}

/// rustfmt's arguments for a file of an `edition` package.
pub fn rustfmt_args(edition: u16, extra: &[String], file: &std::path::Path) -> Vec<String> {
    let mut a = vec!["--edition".to_string(), edition.to_string()];
    a.extend(extra.iter().cloned());
    a.push(file.display().to_string());
    a
}

fn rustfmt_files(
    files: &[PathBuf],
    extra: &[String],
) -> Result<(), oxide_workbench::profile::CheckFailure> {
    let fail = |header: Option<String>, message: String| oxide_workbench::profile::CheckFailure {
        title: "Rustfmt".into(),
        header,
        message,
    };
    for f in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "rs"))
    {
        let Some(pkg) = crate::refactor::model::package_of(f) else {
            continue;
        };
        let edition = crate::refactor::model::package_edition(&pkg);
        let out = std::process::Command::new("rustfmt")
            .args(rustfmt_args(edition, extra, f))
            .current_dir(&pkg)
            .output();
        match out {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(fail(None, "Rustfmt is not installed.".into()));
            }
            Err(e) => return Err(fail(None, format!("Failed to run rusfmt.\n{e}"))),
            Ok(o) if !o.status.success() => {
                let text = String::from_utf8_lossy(&o.stderr).trim().to_string();
                let message = if text.is_empty() {
                    "Failed to run rusfmt.".to_string()
                } else {
                    text
                };
                return Err(fail(
                    Some(format!("Rustfmt failed to format {}", f.display())),
                    message,
                ));
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn rustfmt_before_a_commit_takes_the_edition_and_extra_arguments() {
        let a = super::rustfmt_args(
            2021,
            &["--config".into(), "max_width=80".into()],
            std::path::Path::new("/p/src/a.rs"),
        );
        assert_eq!(
            a,
            [
                "--edition",
                "2021",
                "--config",
                "max_width=80",
                "/p/src/a.rs"
            ]
        );
        let c = super::commit_check();
        assert_eq!((c.title, c.setting), ("Run rustfmt", "rust.commit.rustfmt"));
    }

    /// Reformat Code's rustfmt (D-1075): with Rust Glancer, the package's
    /// edition and the Code Style's options, in the package's folder; with
    /// rust-analyzer, none (its formatting takes them).
    #[test]
    fn reformat_runs_rustfmt_with_the_code_style_where_rust_glancer_serves() {
        use oxide_workbench::settings::{Scope, Settings};
        let dir = std::env::temp_dir().join(format!(
            "oxide-fmt-formatter-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"a\"\nedition = \"2024\"\n",
        )
        .unwrap();
        let file = dir.join("src/lib.rs");
        let mut s = Settings::default();
        s.declare(super::super::code_style::settings());
        s.declare(oxide_workbench::language::Language::contributions(&crate::Rust).settings);
        s.set(
            "rust.rustfmt.extra_args",
            Some(serde_json::json!("--config max_width=80")),
            Scope::Global,
        );
        let f = super::formatter();
        assert_eq!(f.extensions, ["rs"]);
        let c = (f.command)(&s, &file).expect("with Rust Glancer");
        assert_eq!(c.program, "rustfmt");
        assert_eq!(&c.args[..2], ["--edition", "2024"]);
        assert!(c.args.windows(2).any(|w| w == ["--config", "max_width=80"]));
        assert!(
            !c.args.iter().any(|a| a.ends_with("lib.rs")),
            "its text on stdin"
        );
        assert_eq!(c.dir, dir);
        s.set(
            crate::server::SERVER,
            Some(serde_json::json!(crate::server::ANALYZER)),
            Scope::Global,
        );
        assert!(
            (f.command)(&s, &file).is_none(),
            "rust-analyzer formats with them"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cargo_fmt_args_take_rustfmts_after_a_separator() {
        assert_eq!(super::args(""), ["fmt", "--all"]);
        assert_eq!(
            super::args(" --config  max_width=80 "),
            ["fmt", "--all", "--", "--config", "max_width=80"]
        );
    }
}

/// The Problems tool window's **Rustfmt** tab (S23, RustRover's): `cargo
/// fmt --all --check` in the project (with the Rust page's rustfmt
/// arguments, the project's environment and toolchain), each place
/// rustfmt would change listed as a warning, and what it reported as
/// errors (code it can't format) as errors.
pub fn problems_tab() -> oxide_workbench::profile::ProblemsTab {
    oxide_workbench::profile::ProblemsTab {
        title: "Rustfmt",
        prepare: std::rc::Rc::new(|settings: &Settings, root: &std::path::Path| {
            let extra = super::code_style::rustfmt_extra(settings).join(" ");
            let mut env = oxide_workbench::settings::project_env(settings);
            env.extend(super::toolchain::run_env(settings));
            let root = root.to_path_buf();
            Box::new(move || {
                let mut a = args(&extra);
                // `--check` goes to cargo fmt, before rustfmt's own.
                a.insert(2, "--check".into());
                let Ok(out) = std::process::Command::new("cargo")
                    .args(&a)
                    .envs(env)
                    .current_dir(&root)
                    .output()
                else {
                    return Vec::new();
                };
                check_problems(
                    &String::from_utf8_lossy(&out.stdout),
                    &String::from_utf8_lossy(&out.stderr),
                    &root,
                )
            })
        }),
    }
}

/// What `cargo fmt --check` said, by file: each diff hunk (`Diff in
/// path:line:`, or older rustfmt's `Diff in path at line N:`) a warning at
/// its line, with how many lines would change; each `error` with a `-->
/// path:line:col` an error there.
pub fn check_problems(
    stdout: &str,
    stderr: &str,
    root: &std::path::Path,
) -> Vec<(PathBuf, Vec<oxide_lsp::Diagnostic>)> {
    use oxide_lsp::{Diagnostic, Position, Range, Severity};
    let mut by_file: Vec<(PathBuf, Vec<Diagnostic>)> = Vec::new();
    let mut add = |path: &str, line: u32, col: u32, severity: Severity, message: String| {
        let p = PathBuf::from(path);
        let p = if p.is_absolute() { p } else { root.join(p) };
        let d = Diagnostic {
            range: Range {
                start: Position {
                    line,
                    character: col,
                },
                end: Position {
                    line,
                    character: col,
                },
            },
            severity,
            message,
            code: None,
            source: Some("rustfmt".into()),
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        };
        match by_file.iter_mut().find(|(q, _)| *q == p) {
            Some((_, list)) => list.push(d),
            None => by_file.push((p, vec![d])),
        }
    };
    // Diff hunks: the header, then `-`/`+`/` ` lines.
    // (path, line, lines taken out, lines put in).
    let mut hunk: Option<(String, u32, usize, usize)> = None;
    let flush = |hunk: &mut Option<(String, u32, usize, usize)>,
                 add: &mut dyn FnMut(&str, u32, u32, Severity, String)| {
        if let Some((path, line, out, put)) = hunk.take() {
            let changed = if out > 0 { out } else { put };
            let what = if changed == 1 {
                "1 line".to_string()
            } else {
                format!("{changed} lines")
            };
            add(
                &path,
                line.saturating_sub(1),
                0,
                Severity::Warning,
                format!("Not formatted as rustfmt formats it ({what} would change)"),
            );
        }
    };
    let stdout = without_escapes(stdout);
    let stderr = without_escapes(stderr);
    for l in stdout.lines() {
        if let Some(rest) = l.strip_prefix("Diff in ") {
            flush(&mut hunk, &mut add);
            let rest = rest.trim_end().trim_end_matches(':');
            let parsed = match rest.rsplit_once(" at line ") {
                Some((p, n)) => n.trim().parse().ok().map(|n| (p.to_string(), n)),
                None => rest
                    .rsplit_once(':')
                    .and_then(|(p, n)| Some((p.to_string(), n.trim().parse().ok()?))),
            };
            hunk = parsed.map(|(p, n)| (p, n, 0, 0));
        } else if let Some(h) = hunk.as_mut() {
            if l.starts_with('-') {
                h.2 += 1;
            } else if l.starts_with('+') {
                h.3 += 1;
            }
        }
    }
    flush(&mut hunk, &mut add);
    // Errors: `error[…]: message`, then ` --> path:line:col`.
    let mut message: Option<String> = None;
    for l in stderr.lines() {
        let t = l.trim_start();
        if let Some(m) = t.strip_prefix("error") {
            let m = m.split_once(": ").map_or(m, |(_, m)| m).trim();
            message = Some(m.to_string());
        } else if let Some(place) = t.strip_prefix("--> ")
            && let Some(m) = message.take()
        {
            // `path:line:col` (rustfmt's own: `path:line:from:to`).
            let parts: Vec<&str> = place.trim().split(':').collect();
            let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            if let Some(k) = (1..parts.len()).find(|&k| numeric(parts[k])) {
                let path = parts[..k].join(":");
                let line: u32 = parts[k].parse().unwrap_or(1);
                let col: u32 = parts.get(k + 1).and_then(|c| c.parse().ok()).unwrap_or(1);
                add(
                    &path,
                    line.saturating_sub(1),
                    col.saturating_sub(1),
                    Severity::Error,
                    m,
                );
            }
        }
    }
    by_file
}

/// `text` without terminal escapes (rustfmt colours its diff even into
/// a pipe): `ESC [ … letter` and `ESC ( letter`.
fn without_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            Some('(' | ')') => {
                chars.next();
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod check_tests {
    use super::*;

    #[test]
    fn what_cargo_fmt_check_says() {
        let out = "Diff in /p/src/main.rs:3:\n fn main() {\n\u{1b}[31m-    let x=1;\n\u{1b}(B\u{1b}[m\u{1b}[32m+    let x = 1;\n\u{1b}(B\u{1b}[m }\nDiff in /p/src/lib.rs at line 10:\n-a\n-b\n+ab\n";
        let err = "error[internal]: line formatted, but exceeded maximum width (maximum: 100 (see `max_width` option), found: 120)\n --> /p/src/lib.rs:20:101:120\n";
        let found = check_problems(out, err, std::path::Path::new("/p"));
        let summary: Vec<(String, Vec<(u32, String)>)> = found
            .iter()
            .map(|(p, d)| {
                (
                    p.display().to_string(),
                    d.iter()
                        .map(|d| (d.range.start.line, d.message.clone()))
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "/p/src/main.rs".to_string(),
                    vec![(2, "Not formatted as rustfmt formats it (1 line would change)".to_string())]
                ),
                (
                    "/p/src/lib.rs".to_string(),
                    vec![
                        (9, "Not formatted as rustfmt formats it (2 lines would change)".to_string()),
                        (19, "line formatted, but exceeded maximum width (maximum: 100 (see `max_width` option), found: 120)".to_string()),
                    ]
                ),
            ]
        );
    }
}
