//! The external linter (D-711), RustRover's Settings ▸ Rust ▸ External
//! Linters: Clippy or `cargo check`, extra arguments, the toolchain's
//! channel, environment variables, and whether it runs on the fly (after
//! each save, through rust-analyzer's check). With Clippy, the inspection
//! profile's lints join its arguments: a lint off by default but turned
//! on is `-W`, one on by default but turned off is `-A` (D-710). Cargo
//! Check takes no lint flags (`cargo check` has no `--` for the compiler,
//! and `RUSTFLAGS` would rebuild everything and override the project's
//! own; D-716): a lint turned off is hidden in the editor instead, as
//! the profile hides any inspection. The status bar shows the linter, and
//! Run External Linter in the Cargo window runs it over the workspace.

use std::rc::Rc;

use oxide_workbench::inspections::Store;
use oxide_workbench::settings::{Scope, SettingDef, Settings};
use serde_json::json;

pub const PAGE: &str = "Languages & Frameworks/Rust/External Linters";

/// The linter's settings (`cargo.check_*` keep their names from D-125).
pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(
            "cargo.check_command",
            "External tool",
            PAGE,
            &[("clippy", "Clippy"), ("check", "Cargo Check")],
            "clippy",
        )
        .per_project(),
        SettingDef::text("cargo.check_args", "Additional arguments", PAGE, "")
            .help("Passed to the tool after its own, e.g. `--all-features` or `-- -W clippy::pedantic`.")
            .per_project(),
        SettingDef::choice(
            "cargo.check_channel",
            "Channel",
            PAGE,
            &[
                ("", "Default"),
                ("stable", "Stable"),
                ("beta", "Beta"),
                ("nightly", "Nightly"),
                ("dev", "Dev"),
            ],
            "",
        )
        .help("The toolchain it runs with (`RUSTUP_TOOLCHAIN`); Default: the project's.")
        .per_project(),
        SettingDef::text("cargo.check_env", "Environment variables", PAGE, "")
            .help("`NAME=value` pairs separated by spaces or semicolons.")
            .per_project(),
        SettingDef::bool("cargo.check_on_save", "Run external linter on the fly", PAGE, true)
            .help("Runs the tool after every save, autosaves included; its problems show in the editor and the Problems window.")
            .per_project(),
    ]
}

/// What the linter runs with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linter {
    pub clippy: bool,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub on_the_fly: bool,
}

/// `NAME=value` pairs (spaces or semicolons between them).
pub fn parse_env(text: &str) -> Vec<(String, String)> {
    text.split([';', ' ', '\n'])
        .filter_map(|p| {
            let (k, v) = p.trim().split_once('=')?;
            (!k.trim().is_empty()).then(|| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

/// The inspection profile's lints as Clippy's flags (D-710): on but off
/// by default, `-W`; off but on by default, `-A`. Only the profile's
/// setting for everywhere counts (a scope's can't be said on a command
/// line). None for Cargo Check (D-716).
pub fn lint_flags(s: &Settings, clippy: bool) -> Vec<String> {
    if !clippy {
        return Vec::new();
    }
    let store = Store::from_settings(s);
    let profile = store.profile();
    if profile.entries.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (_, name, default, ..) in crate::inspections::lints().chain(super::clippy::lints()) {
        let Some(on) = profile.entries.get(name).and_then(|e| e.enabled) else {
            continue;
        };
        let by_default = default != "allow";
        if on && !by_default {
            out.extend(["-W".to_string(), name.to_string()]);
        } else if !on && by_default {
            out.extend(["-A".to_string(), name.to_string()]);
        }
    }
    out
}

impl Linter {
    pub fn from_settings(s: &Settings) -> Self {
        let clippy = s.text("cargo.check_command") != "check";
        let mut args: Vec<String> = s
            .text("cargo.check_args")
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let flags = lint_flags(s, clippy);
        if !flags.is_empty() {
            if !args.iter().any(|a| a == "--") {
                args.push("--".into());
            }
            args.extend(flags);
        }
        let mut env = parse_env(&s.text("cargo.check_env"));
        let channel = s.text("cargo.check_channel");
        if !channel.trim().is_empty() {
            env.push(("RUSTUP_TOOLCHAIN".into(), channel.trim().to_string()));
        }
        Self {
            clippy,
            args,
            env,
            on_the_fly: s.bool("cargo.check_on_save"),
        }
    }

    /// rust-analyzer's `check` settings.
    pub fn server_settings(&self) -> serde_json::Value {
        let env: serde_json::Map<String, serde_json::Value> = self
            .env
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect();
        json!({
            "checkOnSave": self.on_the_fly,
            "check": {
                "command": if self.clippy { "clippy" } else { "check" },
                "extraArgs": self.args,
                "extraEnv": env,
            },
        })
    }

    /// The tool's name, as the status bar shows it.
    pub fn name(&self) -> &'static str {
        if self.clippy { "Clippy" } else { "Cargo Check" }
    }
}

/// The status bar's linter (RustRover's external linter widget): its
/// tool, and whether it runs on the fly; choosing switches either.
pub fn status_choice() -> oxide_workbench::profile::StatusChoice {
    oxide_workbench::profile::StatusChoice {
        // Only what it shows is read (the label is asked for whenever the
        // settings change; D-729).
        label: Rc::new(|s| {
            let name = if s.text("cargo.check_command") != "check" {
                "Clippy"
            } else {
                "Cargo Check"
            };
            if s.bool("cargo.check_on_save") {
                name.to_string()
            } else {
                format!("{name} (off)")
            }
        }),
        choices: Rc::new(|s| {
            let l = Linter::from_settings(s);
            let fly = if l.on_the_fly {
                "Don't run on the fly"
            } else {
                "Run on the fly"
            };
            (
                vec![
                    ("clippy".into(), "Clippy".into()),
                    ("check".into(), "Cargo Check".into()),
                    ("fly".into(), fly.into()),
                ],
                Some(if l.clippy { 0 } else { 1 }),
            )
        }),
        choose: Rc::new(|s, v| match v {
            "fly" => {
                let on = s.bool("cargo.check_on_save");
                s.set("cargo.check_on_save", Some(json!(!on)), Scope::Project);
            }
            v => {
                s.set("cargo.check_command", Some(json!(v)), Scope::Project);
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        let mut defs = super::settings();
        defs.extend(oxide_workbench::settings::platform());
        Settings::new(defs)
    }

    #[test]
    fn arguments_channel_environment_and_profile_lints() {
        let mut s = settings();
        s.set(
            "cargo.check_args",
            Some(json!("--all-features")),
            Scope::Project,
        );
        s.set(
            "cargo.check_channel",
            Some(json!("nightly")),
            Scope::Project,
        );
        s.set("cargo.check_env", Some(json!("A=1; B=two")), Scope::Project);
        let mut store = Store::from_settings(&s);
        store
            .profile_mut()
            .set_enabled("clippy::unwrap_used", Some(true));
        store
            .profile_mut()
            .set_enabled("clippy::len_zero", Some(false));
        store
            .profile_mut()
            .set_enabled("unused_variables", Some(true));
        store.write(&mut s);
        let l = Linter::from_settings(&s);
        assert_eq!(
            l.args,
            [
                "--all-features",
                "--",
                "-W",
                "clippy::unwrap_used",
                "-A",
                "clippy::len_zero"
            ]
        );
        assert_eq!(
            l.env,
            [
                ("A".into(), "1".into()),
                ("B".into(), "two".into()),
                ("RUSTUP_TOOLCHAIN".into(), "nightly".into())
            ]
        );
        let v = l.server_settings();
        assert_eq!(v["check"]["command"], "clippy");
        assert_eq!(v["check"]["extraEnv"]["RUSTUP_TOOLCHAIN"], "nightly");
        // Cargo Check: no lint flags at all (D-716).
        s.set("cargo.check_command", Some(json!("check")), Scope::Project);
        assert_eq!(Linter::from_settings(&s).args, ["--all-features"]);
    }

    /// D-716: turning off a lint that's on by default (the review's
    /// `dead_code`) made Cargo Check `cargo check -- -A dead_code`, which
    /// cargo refuses; Clippy takes it.
    #[test]
    fn a_default_on_lint_turned_off_never_breaks_cargo_check() {
        let mut s = settings();
        let mut store = Store::from_settings(&s);
        store.profile_mut().set_enabled("dead_code", Some(false));
        store.write(&mut s);
        assert_eq!(Linter::from_settings(&s).args, ["--", "-A", "dead_code"]);
        s.set("cargo.check_command", Some(json!("check")), Scope::Project);
        let l = Linter::from_settings(&s);
        assert!(l.args.is_empty(), "{:?}", l.args);
        assert!(!l.args.iter().any(|a| a == "--"));
        assert_eq!(l.server_settings()["check"]["extraArgs"], json!([]));
    }

    #[test]
    fn the_status_bar_switches_the_tool_and_on_the_fly() {
        let mut s = settings();
        let c = status_choice();
        assert_eq!((c.label)(&s), "Clippy");
        (c.choose)(&mut s, "fly");
        assert_eq!((c.label)(&s), "Clippy (off)");
        (c.choose)(&mut s, "check");
        assert_eq!((c.label)(&s), "Cargo Check (off)");
    }
}
