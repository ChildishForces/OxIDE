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
        self.extra = settings.text("rust.rustfmt.extra_args");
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
            let extra: Vec<String> = settings
                .text("rust.rustfmt.extra_args")
                .split_whitespace()
                .map(str::to_string)
                .collect();
            Box::new(move |files: &[PathBuf]| rustfmt_files(files, &extra))
        }),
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

    #[test]
    fn cargo_fmt_args_take_rustfmts_after_a_separator() {
        assert_eq!(super::args(""), ["fmt", "--all"]);
        assert_eq!(
            super::args(" --config  max_width=80 "),
            ["fmt", "--all", "--", "--config", "max_width=80"]
        );
    }
}
