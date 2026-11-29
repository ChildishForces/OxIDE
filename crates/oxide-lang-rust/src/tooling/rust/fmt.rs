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
}

impl CargoFmt {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            extra: String::new(),
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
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

#[cfg(test)]
mod tests {
    #[test]
    fn cargo_fmt_args_take_rustfmts_after_a_separator() {
        assert_eq!(super::args(""), ["fmt", "--all"]);
        assert_eq!(
            super::args(" --config  max_width=80 "),
            ["fmt", "--all", "--", "--config", "max_width=80"]
        );
    }
}
