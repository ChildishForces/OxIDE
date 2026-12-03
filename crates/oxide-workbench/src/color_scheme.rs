//! The colour scheme editor's files (D-592): a scheme is a theme (D-339,
//! ADR 0017), and editing one writes the user's theme file, which extends
//! the theme it came from and sets only what was changed. Built-in themes
//! aren't edited: the first change makes a copy of one to change instead,
//! as IntelliJ asks you to.
//!
//! Each function reads the file, changes the one thing and writes it
//! back (as TOML: comments in a hand-written file don't survive).

use std::path::{Path, PathBuf};

use oxide_render::Color;
use oxide_ui::theme::{SyntaxStyle, Theme};

/// IntelliJ's `.icls` colour schemes (S21), read and written by the app's
/// importer (`oxide-import`): a scheme's text as a theme's TOML (its name
/// the fallback), and a theme as a scheme's text.
pub struct Icls {
    pub to_theme: fn(&str, &str) -> Result<String, String>,
    pub from_theme: fn(&Theme) -> String,
}

thread_local! {
    static ICLS: std::cell::Cell<Option<&'static Icls>> = const { std::cell::Cell::new(None) };
}

/// The app's `.icls` converters.
pub fn set_icls(icls: &'static Icls) {
    ICLS.with(|c| c.set(Some(icls)));
}

pub fn icls() -> Option<&'static Icls> {
    ICLS.with(|c| c.get())
}

/// Import a scheme's file (`.icls`, or a theme's `.toml`) into `dir`:
/// the theme's name.
pub fn import(path: &Path, dir: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let stem = path.file_stem().map_or_else(
        || "Imported".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let toml = if path.extension().is_some_and(|e| e == "toml") {
        text
    } else {
        let icls = icls().ok_or("IntelliJ schemes can't be read here")?;
        (icls.to_theme)(&text, &stem)?
    };
    let (theme, _) = Theme::parse(&toml, &stem, oxide_ui::theme::builtin)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = file_for(dir, &theme.name);
    std::fs::write(&file, toml).map_err(|e| e.to_string())?;
    Ok(theme.name)
}

/// `#rrggbb`, or `#rrggbbaa` when it isn't opaque.
pub fn hex(c: Color) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [r, g, b, a] = [byte(c.r), byte(c.g), byte(c.b), byte(c.a)];
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

/// A file name for a theme called `name` in `dir`: its letters and digits
/// lower-cased with `-` between, `.toml`, numbered if taken.
pub fn file_for(dir: &Path, name: &str) -> PathBuf {
    let mut stem: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while stem.contains("--") {
        stem = stem.replace("--", "-");
    }
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "theme" } else { stem };
    let mut path = dir.join(format!("{stem}.toml"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.toml"));
        n += 1;
    }
    path
}

/// A name not among `taken`: `base`, else `base 2`, `base 3`…
pub fn free_name(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !taken.iter().any(|t| t == n))
        .unwrap()
}

fn read(path: &Path) -> std::io::Result<toml::Table> {
    let src = std::fs::read_to_string(path)?;
    src.parse::<toml::Table>()
        .map_err(|e| std::io::Error::other(e.to_string()))
}

fn write(path: &Path, table: &toml::Table) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string_pretty(table).map_err(|e| std::io::Error::other(e.to_string()))?;
    std::fs::write(path, text)
}

/// Copy `from` as a theme called `name` in `dir`: a file that extends it
/// (a built-in), or its file with the name changed (one of the user's).
/// Returns the new file.
pub fn duplicate(from: &Theme, name: &str, dir: &Path) -> std::io::Result<PathBuf> {
    let mut table = match &from.path {
        Some(p) => read(p)?,
        None => {
            let mut t = toml::Table::new();
            t.insert("extends".into(), from.name.clone().into());
            t
        }
    };
    table.insert("name".into(), name.into());
    table.insert("dark".into(), from.dark.into());
    let path = file_for(dir, name);
    write(&path, &table)?;
    Ok(path)
}

/// Call the theme in `path` `name`.
pub fn rename(path: &Path, name: &str) -> std::io::Result<()> {
    let mut table = read(path)?;
    table.insert("name".into(), name.into());
    write(path, &table)
}

/// Back to the theme it extends: everything but its name, appearance and
/// base gone. (A theme extending nothing keeps its colours: there's
/// nothing to go back to.)
pub fn restore_defaults(path: &Path) -> std::io::Result<()> {
    let table = read(path)?;
    if !table.contains_key("extends") {
        return Ok(());
    }
    let kept: toml::Table = table
        .into_iter()
        .filter(|(k, _)| matches!(k.as_str(), "name" | "dark" | "extends"))
        .collect();
    write(path, &kept)
}

/// Set colour key `key` (`editor.selection`) in `path`, or take the base
/// theme's again (`None`).
pub fn set_color(path: &Path, key: &str, color: Option<Color>) -> std::io::Result<()> {
    let mut table = read(path)?;
    let (section, rest) = key.split_once('.').unwrap_or(("ui", key));
    let entry = table
        .entry(section.to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(t) = entry.as_table_mut() else {
        return Err(std::io::Error::other(format!("`{section}` isn't a table")));
    };
    match color {
        Some(c) => {
            t.insert(rest.to_string(), hex(c).into());
        }
        None => {
            t.remove(rest);
        }
    }
    if t.is_empty() {
        table.remove(section);
    }
    write(path, &table)
}

/// Set capture `name`'s style in `path`, or take the base theme's again
/// (`None`).
pub fn set_syntax(path: &Path, name: &str, style: Option<SyntaxStyle>) -> std::io::Result<()> {
    let mut table = read(path)?;
    let entry = table
        .entry("syntax".to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(t) = entry.as_table_mut() else {
        return Err(std::io::Error::other("`syntax` isn't a table"));
    };
    match style {
        Some(s) => {
            let mut v = toml::Table::new();
            if let Some(c) = s.color {
                v.insert("color".into(), hex(c).into());
            }
            for (k, on) in [
                ("bold", s.bold),
                ("italic", s.italic),
                ("underline", s.underline),
                ("strikethrough", s.strikethrough),
            ] {
                if on {
                    v.insert(k.into(), true.into());
                }
            }
            t.insert(name.to_string(), v.into());
        }
        None => {
            t.remove(name);
        }
    }
    if t.is_empty() {
        table.remove("syntax");
    }
    write(path, &table)
}

/// Whether `path` sets `key` itself (not taken from its base): colour keys
/// as `section.rest`, captures as `syntax.name`.
pub fn overrides(path: &Path, key: &str) -> bool {
    let Ok(table) = read(path) else {
        return false;
    };
    let (section, rest) = key.split_once('.').unwrap_or(("ui", key));
    table
        .get(section)
        .and_then(|t| t.as_table())
        .is_some_and(|t| t.contains_key(rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Import Scheme (S21): a theme's file copied in under its name; an
    /// `.icls` through the app's converter.
    #[test]
    fn schemes_import() {
        let dir = std::env::temp_dir().join(format!("oxide-scheme-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("mine.toml");
        std::fs::write(&src, "name = \"Mine\"\nextends = \"Dark\"\n").unwrap();
        let themes = dir.join("themes");
        assert_eq!(import(&src, &themes).unwrap(), "Mine");
        assert!(themes.join("mine.toml").exists());
        static ICLS: Icls = Icls {
            to_theme: |_, name| Ok(format!("name = {name:?}\nextends = \"Light\"\n")),
            from_theme: |t| t.name.clone(),
        };
        set_icls(&ICLS);
        let src = dir.join("Classic.icls");
        std::fs::write(&src, "<scheme/>").unwrap();
        assert_eq!(import(&src, &themes).unwrap(), "Classic");
        let bad = dir.join("bad.toml");
        std::fs::write(&bad, "name = 3").unwrap();
        assert!(import(&bad, &themes).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-scheme-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn load(path: &Path) -> Theme {
        let src = std::fs::read_to_string(path).unwrap();
        let (t, warnings) = Theme::parse(&src, "x", oxide_ui::theme::builtin).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        t
    }

    /// A built-in copied: a file extending it; a colour and a style set
    /// load as set, the rest as the built-in's; taken back, they're the
    /// built-in's again; Restore Defaults leaves only the name and base.
    #[test]
    fn duplicate_edit_restore() {
        let d = dir("edit");
        let dark = oxide_ui::theme::builtin("Dark").unwrap();
        let path = duplicate(dark, "My Dark", &d).unwrap();
        assert_eq!(path, d.join("my-dark.toml"));
        let i = oxide_ui::theme::KEYS
            .iter()
            .position(|k| *k == "editor.selection")
            .unwrap();
        let red = Color::hex(0xff0000);
        set_color(&path, "editor.selection", Some(red)).unwrap();
        let bold = SyntaxStyle {
            color: Some(Color::hex(0x00ff00)),
            bold: true,
            ..Default::default()
        };
        set_syntax(&path, "keyword", Some(bold)).unwrap();
        set_syntax(&path, "constant.builtin", Some(bold)).unwrap();
        let t = load(&path);
        assert_eq!(t.name, "My Dark");
        assert_eq!(t.colors[i], red);
        assert_eq!(t.syntax("keyword"), Some(Some(bold)));
        assert_eq!(
            t.syntax("constant.builtin"),
            Some(Some(bold)),
            "a dotted name"
        );
        assert!(overrides(&path, "editor.selection") && overrides(&path, "syntax.keyword"));
        set_color(&path, "editor.selection", None).unwrap();
        assert_eq!(load(&path).colors[i], dark.colors[i], "the base's again");
        restore_defaults(&path).unwrap();
        let t = load(&path);
        assert_eq!(t.syntax("keyword"), dark.syntax("keyword"));
        rename(&path, "Mine").unwrap();
        assert_eq!(load(&path).name, "Mine");
        // A copy of the user's own theme keeps its changes.
        set_color(&path, "editor.selection", Some(red)).unwrap();
        let mut mine = load(&path);
        mine.path = Some(path.clone());
        let again = duplicate(&mine, "Mine 2", &d).unwrap();
        assert_eq!(load(&again).colors[i], red);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_and_files() {
        let d = dir("names");
        assert_eq!(file_for(&d, "My Theme!"), d.join("my-theme.toml"));
        std::fs::write(d.join("my-theme.toml"), "").unwrap();
        assert_eq!(file_for(&d, "My Theme"), d.join("my-theme-2.toml"));
        let taken = vec!["Dark copy".to_string(), "Dark copy 2".to_string()];
        assert_eq!(free_name("Dark copy", &taken), "Dark copy 3");
        assert_eq!(free_name("Light copy", &taken), "Light copy");
        assert_eq!(hex(Color::hex(0x123456)), "#123456");
        let _ = std::fs::remove_dir_all(&d);
    }
}
