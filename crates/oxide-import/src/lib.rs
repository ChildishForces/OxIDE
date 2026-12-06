//! Import Settings (D-903): other editors' settings on this machine, read
//! as OxIDE's. VS Code and the editors built from it (`vscode`), and
//! JetBrains' IDEs (`jetbrains`). The workbench's dialog offers what
//! [`finders`] find and applies what a source reads.

use std::path::{Path, PathBuf};

use oxide_workbench::settings_import::{Finder, Imported, Part};
use serde_json::Value;

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod icls;
mod jetbrains;
mod vscode;

/// The importers, for `settings_import::set_finders`.
pub fn finders() -> Vec<Finder> {
    vec![vscode::find, jetbrains::find]
}

/// The docs page about importing.
pub fn docs() -> Vec<oxide_workbench::docs::DocPage> {
    vec![
        oxide_workbench::docs::page(
            "import-settings",
            include_str!("../docs/import-settings.md"),
        )
        .with_screenshots(doc_shots::SCREENSHOTS),
    ]
}

/// The folder applications keep their settings in: `~/Library/Application
/// Support` on macOS, `%APPDATA%` on Windows, `~/.config` elsewhere.
fn config_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Application Support"));
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(PathBuf::from);
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")))
}

/// What a reader collects: settings by part, as `Imported`'s.
#[derive(Default)]
struct Collect(Imported);

impl Collect {
    fn set(&mut self, part: Part, key: &str, value: Value) {
        self.0.settings.push((part, key.to_string(), value));
    }

    fn skip(&mut self, what: impl Into<String>) {
        self.0.skipped.push(what.into());
    }
}

/// OxIDE's IDE zoom nearest to `factor` (1.0 is 100%).
fn zoom_choice(factor: f64) -> String {
    let choices = oxide_workbench::settings::ZOOMS
        .iter()
        .filter_map(|(v, _)| v.parse::<f64>().ok());
    let want = factor * 100.0;
    let best = choices
        .min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()))
        .unwrap_or(100.0);
    format!("{best}")
}

/// A theme's name says light or dark: OxIDE's Light or Dark.
fn theme_for(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n.contains("light") || n.contains("white") || n.contains("day") {
        "Light"
    } else {
        "Dark"
    }
}

/// Whether `p` is a file (a source counts only with something to read).
fn exists(p: &Path) -> bool {
    p.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooms_and_themes() {
        assert_eq!(zoom_choice(1.0), "100");
        assert_eq!(zoom_choice(1.44), "150");
        assert_eq!(zoom_choice(0.83), "80");
        assert_eq!(theme_for("Default Light Modern"), "Light");
        assert_eq!(theme_for("Islands Dark"), "Dark");
        assert_eq!(theme_for("Monokai"), "Dark");
    }
}
