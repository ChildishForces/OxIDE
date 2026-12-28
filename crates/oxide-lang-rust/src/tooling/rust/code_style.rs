//! Settings ▸ Editor ▸ Code Style ▸ Rust (S22): RustRover's Rust code
//! style page, as rustfmt's options, since rustfmt is what formats Rust
//! here (D-593). Each is "As rustfmt.toml says" until set; set ones go to
//! rustfmt as `--config` wherever it runs (Reformat Code through
//! rust-analyzer, Reformat Cargo Project, the commit check), over the
//! project's `rustfmt.toml`. A preview formats a sample with them.

use std::io::Write;
use std::path::Path;

use oxide_workbench::settings::{SettingDef, Settings};

pub const PAGE: &str = "Editor/Code Style/Rust";

/// Unset: the project's `rustfmt.toml`, else rustfmt's own default.
const UNSET: (&str, &str) = ("", "As rustfmt.toml says");

/// The options: setting key, rustfmt's name, title, its choices (empty:
/// a number), section, help.
struct Opt {
    key: &'static str,
    name: &'static str,
    title: &'static str,
    choices: &'static [(&'static str, &'static str)],
    section: &'static str,
    help: &'static str,
}

const YES_NO: &[(&str, &str)] = &[UNSET, ("true", "Yes"), ("false", "No")];

const OPTS: &[Opt] = &[
    Opt {
        key: "rust.style.max_width",
        name: "max_width",
        title: "Hard wrap at",
        choices: &[],
        section: "Wrapping",
        help: "The longest a line may be (rustfmt's max_width, 100 unless set). 0: as rustfmt.toml says.",
    },
    Opt {
        key: "rust.style.use_small_heuristics",
        name: "use_small_heuristics",
        title: "Width heuristics",
        choices: &[
            UNSET,
            ("Default", "Default"),
            ("Off", "Off"),
            ("Max", "Max"),
        ],
        section: "Wrapping",
        help: "When short calls, structs and chains stay on one line: Default scales rustfmt's limits with the width; Off keeps the fixed ones; Max lets them use the whole width.",
    },
    Opt {
        key: "rust.style.fn_params_layout",
        name: "fn_params_layout",
        title: "Function parameters",
        choices: &[
            UNSET,
            ("Tall", "Tall"),
            ("Compressed", "Compressed"),
            ("Vertical", "Vertical"),
        ],
        section: "Wrapping",
        help: "Parameters that don't fit on a line: Tall puts each on its own line, Compressed fills lines, Vertical always one a line.",
    },
    Opt {
        key: "rust.style.hard_tabs",
        name: "hard_tabs",
        title: "Use tab character",
        choices: YES_NO,
        section: "Tabs and Indents",
        help: "Indent with tabs rather than spaces.",
    },
    Opt {
        key: "rust.style.tab_spaces",
        name: "tab_spaces",
        title: "Indent",
        choices: &[],
        section: "Tabs and Indents",
        help: "Columns an indent takes (4 unless set). 0: as rustfmt.toml says.",
    },
    Opt {
        key: "rust.style.newline_style",
        name: "newline_style",
        title: "Line separator",
        choices: &[
            UNSET,
            ("Auto", "As the file has them"),
            ("Native", "The system's"),
            ("Unix", "Unix and macOS (\\n)"),
            ("Windows", "Windows (\\r\\n)"),
        ],
        section: "Tabs and Indents",
        help: "",
    },
    Opt {
        key: "rust.style.reorder_imports",
        name: "reorder_imports",
        title: "Sort imports",
        choices: YES_NO,
        section: "Imports and Modules",
        help: "use declarations in a group sorted by name.",
    },
    Opt {
        key: "rust.style.reorder_modules",
        name: "reorder_modules",
        title: "Sort mod declarations",
        choices: YES_NO,
        section: "Imports and Modules",
        help: "",
    },
    Opt {
        key: "rust.style.use_field_init_shorthand",
        name: "use_field_init_shorthand",
        title: "Field init shorthand",
        choices: YES_NO,
        section: "Other",
        help: "`Point { x: x }` written `Point { x }`.",
    },
    Opt {
        key: "rust.style.use_try_shorthand",
        name: "use_try_shorthand",
        title: "Try shorthand",
        choices: YES_NO,
        section: "Other",
        help: "`try!(x)` written `x?`.",
    },
    Opt {
        key: "rust.style.match_block_trailing_comma",
        name: "match_block_trailing_comma",
        title: "Comma after a match arm's block",
        choices: YES_NO,
        section: "Other",
        help: "",
    },
    Opt {
        key: "rust.style.merge_derives",
        name: "merge_derives",
        title: "Merge derives",
        choices: YES_NO,
        section: "Other",
        help: "Several #[derive] on an item merged into one.",
    },
    Opt {
        key: "rust.style.force_explicit_abi",
        name: "force_explicit_abi",
        title: "Explicit extern \"C\"",
        choices: YES_NO,
        section: "Other",
        help: "`extern` written `extern \"C\"`.",
    },
];

/// The page's settings: each option, per project too (the page's This
/// project is IntelliJ's Project scheme), after the preview.
pub fn settings() -> Vec<SettingDef> {
    // The preview first, where it's seen as the options below change.
    let mut out = vec![
        SettingDef::preview("rust.style.preview", "Preview", PAGE, preview)
            .section("Preview")
            .help(
                "A sample formatted by rustfmt with these settings and the project's rustfmt.toml.",
            )
            // Shown in This project too (it stores nothing).
            .per_project(),
    ];
    out.extend(OPTS.iter().map(|o| {
        let d = if o.choices.is_empty() {
            SettingDef::int(o.key, o.title, PAGE, 0, 0, 1000)
        } else {
            SettingDef::choice(o.key, o.title, PAGE, o.choices, "")
        };
        d.section(o.section).help(o.help).per_project()
    }));
    out
}

/// The options set, as rustfmt's `--config` (none when none are).
pub fn config_args(s: &Settings) -> Vec<String> {
    let set: Vec<String> = OPTS
        .iter()
        .filter_map(|o| {
            let v = s.get(o.key);
            let v = match (&v, o.choices.is_empty()) {
                (serde_json::Value::Number(n), true) => {
                    let n = n.as_i64().filter(|n| *n > 0)?;
                    n.to_string()
                }
                (serde_json::Value::String(t), false) if !t.is_empty() => t.clone(),
                _ => return None,
            };
            Some(format!("{}={v}", o.name))
        })
        .collect();
    if set.is_empty() {
        Vec::new()
    } else {
        vec!["--config".into(), set.join(",")]
    }
}

/// rustfmt's arguments from the settings: the Rust page's additional
/// arguments, then the code style's `--config`.
pub fn rustfmt_extra(s: &Settings) -> Vec<String> {
    let mut a: Vec<String> = s
        .text("rust.rustfmt.extra_args")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    a.extend(config_args(s));
    a
}

const SAMPLE: &str = r#"use std::io::{Write, Read};
use std::collections::HashMap;
mod util;
mod config;
#[derive(Debug)]
#[derive(Clone)]
struct Point { x: i32, y: i32 }
extern fn callback(code: i32) -> i32 { code }
fn distance(first_point: &Point, second_point: &Point, scale_factor: f64, offset: f64) -> f64 {
    let dx = (first_point.x - second_point.x) as f64; let dy = (first_point.y - second_point.y) as f64;
    ((dx * dx + dy * dy).sqrt() * scale_factor) + offset
}
fn make(x: i32, y: i32) -> Point { Point { x: x, y: y } }
fn kind(p: &Point) -> &'static str {
    match p.x { 0 => { "origin" } _ => "elsewhere" }
}
fn read(path: &str) -> std::io::Result<String> { let s = std::fs::read_to_string(path)?; Ok(s) }
"#;

/// The sample formatted with the draft's settings (the Settings page's
/// preview).
fn preview(s: &Settings, root: Option<&Path>) -> String {
    let mut args = vec![
        "--edition".to_string(),
        "2024".into(),
        "--emit".into(),
        "stdout".into(),
    ];
    // The project's rustfmt.toml, as for its files.
    // (rustfmt fails on a --config-path without one.)
    if let Some(r) = root.filter(|r| {
        ["rustfmt.toml", ".rustfmt.toml"]
            .iter()
            .any(|f| r.join(f).is_file())
    }) {
        args.extend(["--config-path".into(), r.display().to_string()]);
    }
    args.extend(config_args(s));
    let child = std::process::Command::new("rustfmt")
        .args(&args)
        .current_dir(root.unwrap_or(Path::new(".")))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return "rustfmt isn't installed: rustup component add rustfmt".into();
    };
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(SAMPLE.as_bytes());
    }
    match child.wait_with_output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim_end().to_string(),
        Ok(o) => {
            let e = String::from_utf8_lossy(&o.stderr);
            format!(
                "rustfmt couldn't format it: {}",
                e.lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("it failed")
            )
        }
        Err(e) => format!("rustfmt couldn't run: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::settings::Scope;
    use serde_json::json;

    fn settings() -> Settings {
        let mut s = Settings::default();
        s.declare(super::settings());
        s.declare(vec![SettingDef::text(
            "rust.rustfmt.extra_args",
            "Additional arguments",
            "P",
            "",
        )]);
        s
    }

    #[test]
    fn only_what_is_set_goes_to_rustfmt() {
        let mut s = settings();
        assert!(config_args(&s).is_empty());
        s.set("rust.style.max_width", Some(json!(80)), Scope::Global);
        s.set("rust.style.hard_tabs", Some(json!("true")), Scope::Global);
        s.set("rust.style.tab_spaces", Some(json!(0)), Scope::Global);
        s.set(
            "rust.rustfmt.extra_args",
            Some(json!("--unstable-features")),
            Scope::Global,
        );
        assert_eq!(
            rustfmt_extra(&s),
            [
                "--unstable-features",
                "--config",
                "max_width=80,hard_tabs=true"
            ]
        );
    }

    /// The preview, where rustfmt is installed: the settings show in it.
    #[test]
    fn the_preview_follows_the_settings() {
        let mut s = settings();
        let plain = preview(&s, None);
        if plain.starts_with("rustfmt isn't") {
            return;
        }
        assert!(
            plain.contains("fn make(x: i32, y: i32) -> Point {"),
            "{plain}"
        );
        assert!(plain.contains("    Point { x: x, y: y }"), "{plain}");
        s.set("rust.style.hard_tabs", Some(json!("true")), Scope::Global);
        s.set(
            "rust.style.use_field_init_shorthand",
            Some(json!("true")),
            Scope::Global,
        );
        let tabbed = preview(&s, None);
        assert!(tabbed.contains("\tPoint { x, y }"), "{tabbed}");
        // A project without a rustfmt.toml, then with one.
        let dir = std::env::temp_dir().join(format!(
            "oxide-style-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(preview(&s, Some(&dir)).contains("\tPoint { x, y }"));
        s.set(
            "rust.style.use_field_init_shorthand",
            Some(json!("")),
            Scope::Global,
        );
        assert!(preview(&s, Some(&dir)).contains("\tPoint { x: x, y: y }"));
        std::fs::write(
            dir.join("rustfmt.toml"),
            "use_field_init_shorthand = true\n",
        )
        .unwrap();
        let own = preview(&s, Some(&dir));
        assert!(
            own.contains("\tPoint { x, y }"),
            "the project's file: {own}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
