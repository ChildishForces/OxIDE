//! The themes to choose from (D-339, ADR 0017): the built-ins (Dark, Light)
//! and the user's TOML files in `<data dir>/themes`, read again when that
//! folder changes. A user theme with a built-in's name replaces it.

use std::path::PathBuf;
use std::sync::Mutex;

use oxide_ui::theme::{self, Theme};

/// The user's themes, as last read.
static USER: Mutex<Vec<Theme>> = Mutex::new(Vec::new());
/// Plugins' themes (S21), read at start.
static PLUGINS: Mutex<Vec<Theme>> = Mutex::new(Vec::new());

/// Plugins' themes (S21): each file's path and text, parsed (one may
/// extend a built-in); one that can't load is reported and left out.
pub fn set_plugin_themes(files: Vec<(PathBuf, String)>) {
    let mut out: Vec<Theme> = Vec::new();
    for (path, src) in files {
        let fallback = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        match Theme::parse(&src, &fallback, theme::builtin) {
            Ok((mut t, warnings)) => {
                for w in warnings {
                    eprintln!("theme {}: {w}", path.display());
                }
                t.path = Some(path);
                out.push(t);
            }
            Err(e) => eprintln!("theme {}: {e}", path.display()),
        }
    }
    *PLUGINS.lock().unwrap_or_else(|e| e.into_inner()) = out;
}

/// Plugins' syntax colors (D-1797046249): each one's id and its dark and
/// light defaults, under every theme's own styles. A value that can't be
/// read, or a key another plugin gave first, is reported and left out.
/// The theme in use is set again, so what's drawn in it picks them up.
/// Set before plugins' themes are read, so they can refer to them.
pub fn set_plugin_colors(sets: Vec<(String, toml::Table, toml::Table)>) {
    let refs: Vec<(&str, &toml::Table, &toml::Table)> =
        sets.iter().map(|(p, d, l)| (p.as_str(), d, l)).collect();
    for w in theme::set_plugin_syntax(&refs) {
        eprintln!("plugin colors: {w}");
    }
    theme::set_current(theme::current().clone());
}

/// The theme a fresh install uses (the `appearance.theme` default).
pub const DEFAULT: &str = "Dark";

/// Where the user's themes are: `themes` beside `settings.toml`.
pub fn dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(d) = TEST_DIR.with(|d| d.borrow().clone()) {
        return Some(d);
    }
    crate::state::data_dir().map(|d| d.join("themes"))
}

#[cfg(test)]
thread_local! {
    /// A test's own themes folder (never the user's), for this thread.
    pub static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Read the user's themes again. Returns their problems, one message each
/// (a file that can't load; unknown keys and bad colours in one that can).
pub fn reload() -> Vec<String> {
    let Some(d) = dir() else {
        return Vec::new();
    };
    let (themes, errors) = theme::load_dir(&d);
    let mut problems: Vec<String> = errors.iter().map(ToString::to_string).collect();
    for (t, warnings) in &themes {
        let file = t
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| t.name.clone(), |f| f.to_string_lossy().into_owned());
        problems.extend(warnings.iter().map(|w| format!("{file}: {w}")));
    }
    *USER.lock().unwrap_or_else(|e| e.into_inner()) = themes.into_iter().map(|(t, _)| t).collect();
    problems
}

/// Every theme by name, built-ins first, then plugins' and the user's
/// (by name); the user's replaces one of the same name.
pub fn all() -> Vec<Theme> {
    let mut user = USER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for p in PLUGINS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        if !user.iter().any(|u| u.name == p.name) {
            user.push(p.clone());
        }
    }
    // Built-ins keep their places, replaced by a user theme of their name.
    let mut out: Vec<Theme> = theme::builtins()
        .iter()
        .map(|b| user.iter().find(|u| u.name == b.name).unwrap_or(b).clone())
        .collect();
    let mut rest: Vec<Theme> = user
        .iter()
        .filter(|u| !out.iter().any(|t| t.name == u.name))
        .cloned()
        .collect();
    rest.sort_by_key(|t| t.name.to_lowercase());
    out.extend(rest);
    out
}

/// The theme called `name`, else the default.
pub fn find(name: &str) -> Theme {
    all()
        .into_iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| theme::builtin(DEFAULT).expect("built-in").clone())
}

/// The Settings dialog's choices: (value, label), both the name. Themes are
/// the user's, not the project's: the project folder isn't used.
pub fn names(_project: Option<&std::path::Path>) -> Vec<(String, String)> {
    all()
        .into_iter()
        .map(|t| {
            let label = if t.path.is_some() {
                format!("{} (custom)", t.name)
            } else {
                t.name.clone()
            };
            (t.name, label)
        })
        .collect()
}
