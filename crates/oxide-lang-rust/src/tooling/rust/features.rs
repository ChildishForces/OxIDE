//! Cargo's features and the target rust-analyzer analyses for (D-602),
//! RustRover's: a checkbox in the gutter beside each feature in
//! `Cargo.toml`'s `[features]` and each `feature = "…"` in a `cfg`, on
//! while the feature is (asked for, or on by default and what those turn
//! on); a click flips it in the project's settings (`cargo.features`,
//! `cargo.no_default_features`), and rust-analyzer restarts with them.
//! The status bar shows the target, and lists this machine's and those
//! rustup has installed to switch to (`cargo.target`).

use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

use oxide_workbench::profile::{GutterToggles, StatusChoice};
use oxide_workbench::settings::{Scope, Settings};
use serde_json::json;

use super::Package;
use super::window::View;

/// The features in `Cargo.toml`'s `[features]` table (not `default`), or
/// in a Rust file's `cfg` attributes and `cfg!`s: (0-based line, name).
pub fn find(name: &str, text: &str) -> Vec<(usize, String)> {
    if name == "Cargo.toml" {
        manifest_features(text)
    } else {
        cfg_features(text)
    }
}

fn manifest_features(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == "[features]";
            continue;
        }
        if !inside || t.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = t.split_once('=') {
            let key = key.trim().trim_matches('"');
            if !key.is_empty() && key != "default" {
                out.push((i, key.to_string()));
            }
        }
    }
    out
}

fn cfg_features(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        let cfg = (t.starts_with("#[") || t.starts_with("#![")) && t.contains("cfg")
            || t.contains("cfg!(");
        if !cfg || t.starts_with("//") {
            continue;
        }
        let mut rest = t;
        while let Some(at) = rest.find("feature") {
            rest = &rest[at + "feature".len()..];
            let after = rest.trim_start();
            let Some(after) = after.strip_prefix('=') else {
                continue;
            };
            let after = after.trim_start();
            let Some(after) = after.strip_prefix('"') else {
                continue;
            };
            if let Some(end) = after.find('"') {
                out.push((i, after[..end].to_string()));
                rest = &after[end..];
            }
        }
    }
    out
}

/// The features on: those asked for, and (unless default features are
/// off) each package's defaults; with what they turn on, across the
/// workspace. `None`: every feature (`all`).
pub fn enabled(
    packages: &[Package],
    asked: &[String],
    no_default: bool,
) -> Option<BTreeSet<String>> {
    if asked.iter().any(|f| f == "all") {
        return None;
    }
    let mut on: BTreeSet<String> = asked.iter().cloned().collect();
    let mut todo: Vec<String> = asked.to_vec();
    if !no_default {
        todo.push("default".into());
    }
    while let Some(f) = todo.pop() {
        for p in packages {
            for (name, turns_on) in &p.features {
                if *name != f {
                    continue;
                }
                for t in turns_on {
                    // Another feature of its own, not `dep:x` or `x/y`.
                    if t.contains(':') || t.contains('/') {
                        continue;
                    }
                    if on.insert(t.clone()) {
                        todo.push(t.clone());
                    }
                }
            }
        }
    }
    on.remove("default");
    Some(on)
}

/// Whether `feature` is on with these settings.
fn is_on(packages: &[Package], s: &Settings, feature: &str) -> bool {
    let asked = crate::list(&s.text("cargo.features"));
    enabled(packages, &asked, s.bool("cargo.no_default_features"))
        .is_none_or(|on| on.contains(feature))
}

/// Turn `feature` on or off. On: asked for. Off: no longer asked for;
/// if a default still turns it on, default features go off and the other
/// defaults are asked for instead.
pub fn set(packages: &[Package], s: &mut Settings, feature: &str, on: bool) {
    let mut asked = crate::list(&s.text("cargo.features"));
    let mut no_default = s.bool("cargo.no_default_features");
    if asked.iter().any(|f| f == "all") {
        // From every feature to every one but this: listed.
        asked = packages
            .iter()
            .flat_map(|p| p.features.iter().map(|(n, _)| n.clone()))
            .filter(|n| n != "default")
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        no_default = true;
    }
    if on {
        if !asked.iter().any(|f| f == feature) {
            asked.push(feature.to_string());
        }
    } else {
        asked.retain(|f| f != feature);
        let still = enabled(packages, &asked, no_default).is_none_or(|e| e.contains(feature));
        if still && !no_default {
            no_default = true;
            for p in packages {
                for (name, turns_on) in &p.features {
                    if name != "default" {
                        continue;
                    }
                    for d in turns_on {
                        if d != feature
                            && !d.contains(':')
                            && !d.contains('/')
                            && !asked.contains(d)
                        {
                            asked.push(d.clone());
                        }
                    }
                }
            }
        }
    }
    s.set(
        "cargo.features",
        Some(json!(asked.join(", "))),
        Scope::Project,
    );
    s.set(
        "cargo.no_default_features",
        Some(json!(no_default)),
        Scope::Project,
    );
}

/// The packages the last sync found.
fn packages(view: &View) -> Vec<Package> {
    match &*view.packages.borrow() {
        Some(Ok(p)) => p.clone(),
        _ => Vec::new(),
    }
}

/// The checkboxes, reading the sync's packages.
pub fn toggles(view: Rc<View>) -> GutterToggles {
    let (a, b, c) = (view.clone(), view.clone(), view);
    GutterToggles {
        names: vec!["Cargo.toml"],
        extensions: vec!["rs"],
        find,
        is_on: Rc::new(move |s, f| is_on(&packages(&a), s, f)),
        set: Rc::new(move |s, f, on| set(&packages(&b), s, f, on)),
        what: "Feature",
        generation: Rc::new(move || c.synced.get()),
    }
}

/// The status bar's target: the one set, else this machine's.
pub fn target_choice(view: Rc<View>) -> StatusChoice {
    let (a, b) = (view.clone(), view);
    StatusChoice {
        label: Rc::new(move |s| {
            let set = s.text("cargo.target");
            let set = set.trim();
            if set.is_empty() {
                let host = a.targets.borrow().0.clone();
                if host.is_empty() {
                    "Host target".into()
                } else {
                    host
                }
            } else {
                set.to_string()
            }
        }),
        choices: Rc::new(move |s| {
            let (host, installed) = b.targets.borrow().clone();
            let set = s.text("cargo.target");
            let set = set.trim().to_string();
            choices(&host, &installed, &set)
        }),
        choose: Rc::new(|s, v| {
            s.set("cargo.target", Some(json!(v)), Scope::Project);
        }),
    }
}

/// The target choices: this machine's (value empty), then the others
/// installed, then the one set if it isn't installed; and which is set.
pub fn choices(
    host: &str,
    installed: &[String],
    set: &str,
) -> (Vec<(String, String)>, Option<usize>) {
    let mut rows = vec![(
        String::new(),
        if host.is_empty() {
            "This machine's".to_string()
        } else {
            format!("{host} (this machine's)")
        },
    )];
    for t in installed.iter().filter(|t| *t != host) {
        rows.push((t.clone(), t.clone()));
    }
    if !set.is_empty() && !rows.iter().any(|(v, _)| v == set) {
        rows.push((set.to_string(), set.to_string()));
    }
    let at = rows
        .iter()
        .position(|(v, _)| v == set || (set == host && v.is_empty()));
    (rows, at)
}

/// This machine's target (`rustc -vV`'s host) and those rustup has
/// installed (`rustup target list --installed`), run in `root`. Empty
/// where they can't be found.
pub fn targets(root: &Path) -> (String, Vec<String>) {
    let run = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .current_dir(root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let host = run("rustc", &["-vV"])
        .and_then(|v| {
            v.lines()
                .find_map(|l| l.strip_prefix("host:").map(|h| h.trim().to_string()))
        })
        .unwrap_or_default();
    let installed = run("rustup", &["target", "list", "--installed"])
        .map(|v| {
            v.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    (host, installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::profile::LanguageProfile;

    fn package(features: &[(&str, &[&str])]) -> Package {
        Package {
            name: "app".into(),
            version: "0.1.0".into(),
            manifest: "Cargo.toml".into(),
            targets: Vec::new(),
            deps: Vec::new(),
            features: features
                .iter()
                .map(|(n, on)| (n.to_string(), on.iter().map(|s| s.to_string()).collect()))
                .collect(),
        }
    }

    /// Features in the manifest's table (not `default`, not other tables)
    /// and in `cfg`s, several on a line.
    #[test]
    fn features_are_found() {
        let manifest = "[package]\nname = \"a\"\n\n[features]\ndefault = [\"json\"]\njson = [\"dep:serde_json\"]\n# note\nfast = []\n\n[dependencies]\nserde = \"1\"\n";
        assert_eq!(
            find("Cargo.toml", manifest),
            [(5, "json".to_string()), (7, "fast".to_string())]
        );
        let code = "#[cfg(feature = \"json\")]\nfn a() {}\n#[cfg(all(feature=\"x\", not(feature = \"y\")))]\nlet b = cfg!(feature = \"z\");\n// #[cfg(feature = \"no\")]\nlet feature = \"no\";\n";
        let all = find("lib.rs", code);
        let found: Vec<(usize, &str)> = all.iter().map(|(l, f)| (*l, f.as_str())).collect();
        assert_eq!(found, [(0, "json"), (2, "x"), (2, "y"), (3, "z")]);
    }

    /// On: asked for, or a default and what it turns on; `all` is every
    /// one.
    #[test]
    fn which_features_are_on() {
        let p = [package(&[
            ("default", &["json"]),
            ("json", &["dep:serde_json", "pretty"]),
            ("pretty", &[]),
            ("fast", &[]),
        ])];
        let on = |asked: &[&str], no_default| {
            enabled(
                &p,
                &asked.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                no_default,
            )
            .map(|s| s.into_iter().collect::<Vec<_>>())
        };
        assert_eq!(on(&[], false), Some(vec!["json".into(), "pretty".into()]));
        assert_eq!(on(&[], true), Some(vec![]));
        assert_eq!(on(&["fast"], true), Some(vec!["fast".into()]));
        assert_eq!(on(&["all"], true), None);
    }

    /// Flipping: on asks for it; off a default turns defaults off and asks
    /// for the others instead.
    #[test]
    fn flipping_features_changes_the_settings() {
        let p = [package(&[
            ("default", &["json", "log"]),
            ("json", &[]),
            ("log", &[]),
            ("fast", &[]),
        ])];
        let mut s = Settings::default();
        s.declare(
            crate::tooling::rust::RustProfile
                .activate(Path::new("/nowhere"))
                .settings,
        );
        set(&p, &mut s, "fast", true);
        assert_eq!(s.text("cargo.features"), "fast");
        assert!(is_on(&p, &s, "json") && is_on(&p, &s, "fast"));
        set(&p, &mut s, "json", false);
        assert!(s.bool("cargo.no_default_features"));
        assert_eq!(s.text("cargo.features"), "fast, log");
        assert!(!is_on(&p, &s, "json") && is_on(&p, &s, "log"));
        set(&p, &mut s, "fast", false);
        assert_eq!(s.text("cargo.features"), "log");
    }

    /// This machine's first (no value), others installed, an unknown one
    /// set; the current one marked.
    #[test]
    fn target_choices() {
        let installed = [
            "aarch64-apple-darwin".to_string(),
            "wasm32-unknown-unknown".to_string(),
        ];
        let (rows, at) = choices("aarch64-apple-darwin", &installed, "");
        assert_eq!(
            rows,
            [
                (
                    "".to_string(),
                    "aarch64-apple-darwin (this machine's)".to_string()
                ),
                (
                    "wasm32-unknown-unknown".into(),
                    "wasm32-unknown-unknown".into()
                ),
            ]
        );
        assert_eq!(at, Some(0));
        let (rows, at) = choices("aarch64-apple-darwin", &installed, "x86_64-pc-windows-msvc");
        assert_eq!(rows.len(), 3);
        assert_eq!(at, Some(2));
    }
}
