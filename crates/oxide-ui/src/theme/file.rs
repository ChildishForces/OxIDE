//! Theme files (D-339, ADR 0017): TOML, OxIDE's own keys.
//!
//! ```toml
//! name = "My Theme"
//! dark = true
//! extends = "Dark"          # optional: unset keys come from it
//!
//! [palette]                 # optional: names for colours used below
//! blue = "#3574f0"
//!
//! [ui]
//! background = "#1b1c1e"
//! panel = "ui.background"   # another key's colour
//! hover = "#ffffff10"       # #rrggbbaa
//! shadow = "rgba(0, 0, 0, 0.45)"
//! accent = "blue"           # a palette colour
//! selection = { color = "blue", alpha = 0.4 }
//!
//! [syntax]                  # tree-sitter capture names
//! keyword = "#cc7832"
//! "constant.static" = { color = "#9876aa", italic = true }
//! "markup.strong" = { bold = true }
//! punctuation = {}          # known: the default text style
//!
//! [icons]                   # colours swapped in the bundled SVG icons
//! "#ced0d6" = "#6c707e"
//! ```
//!
//! A key's section is its first part: `[ui] text` is `ui.text`, and
//! `[editor] text` is `editor.text` (see `tokens.rs` for every key).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use oxide_render::Color;

use super::tokens::KEYS;

/// A syntax capture's look. `color: None` keeps the colour below it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SyntaxStyle {
    pub color: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

/// A loaded theme.
#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    /// Dark or light: the window's appearance follows it.
    pub dark: bool,
    /// Every token's colour, by index (`tokens::KEYS`).
    pub colors: Box<[Color]>,
    /// Capture name → style; `None` is a known name with the default style
    /// (it stops the prefix fallback).
    syntax: HashMap<String, Option<SyntaxStyle>>,
    /// Icon colour swaps, `0xRRGGBB` → `0xRRGGBB`.
    pub icons: Vec<(u32, u32)>,
    /// The file it was read from (`None` for built-ins).
    pub path: Option<PathBuf>,
}

/// A theme file that couldn't be read, or a problem in one that could.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeError {
    pub path: Option<PathBuf>,
    pub message: String,
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.path {
            Some(p) => write!(f, "{}: {}", p.display(), self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl Theme {
    /// A capture's style, by its exact name: `Some(None)` for a known name
    /// with the default style, `None` for a name the theme doesn't know.
    pub fn syntax(&self, name: &str) -> Option<Option<SyntaxStyle>> {
        self.syntax
            .get(name)
            .copied()
            .or_else(|| plugin_syntax(self.dark, name).map(Some))
    }

    /// A colour key's colour (`editor.caret`), if it's a key.
    pub fn color(&self, key: &str) -> Option<Color> {
        super::Token::from_key(key).map(|t| self.colors[t.0 as usize])
    }

    /// Every capture name the theme styles, sorted (the colour scheme
    /// editor's syntax rows, D-592).
    pub fn syntax_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.syntax.keys().cloned().collect();
        v.extend(
            plugin_syntax_names(self.dark)
                .into_iter()
                .filter(|n| !self.syntax.contains_key(n)),
        );
        v.sort();
        v
    }

    /// Parse a theme file. `base` finds the theme it extends by name.
    /// Returns the theme and its warnings (unknown keys, bad colours: the
    /// rest still loads), or an error when it can't load at all.
    pub fn parse<'a>(
        src: &str,
        fallback_name: &str,
        base: impl Fn(&str) -> Option<&'a Theme>,
    ) -> Result<(Theme, Vec<String>), String> {
        let table: toml::Table = src.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut warnings = Vec::new();
        let name = match table.get("name") {
            Some(toml::Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(_) => return Err("`name` must be a string".into()),
            None => fallback_name.to_string(),
        };
        let dark = match table.get("dark") {
            Some(toml::Value::Boolean(b)) => Some(*b),
            Some(_) => return Err("`dark` must be true or false".into()),
            None => None,
        };
        let base: Option<&Theme> = match table.get("extends") {
            Some(toml::Value::String(s)) => {
                Some(base(s).ok_or_else(|| format!("extends \"{s}\": no theme by that name"))?)
            }
            Some(_) => return Err("`extends` must be a theme's name".into()),
            None => None,
        };
        let dark = dark.or(base.map(|b| b.dark)).unwrap_or(true);

        let mut palette: HashMap<String, toml::Value> = HashMap::new();
        if let Some(t) = table.get("palette") {
            let toml::Value::Table(t) = t else {
                return Err("`palette` must be a table".into());
            };
            palette.extend(t.iter().map(|(k, v)| (k.clone(), v.clone())));
        }

        // Every colour key, flattened: `[editor] text` → `editor.text`.
        let mut entries: HashMap<String, toml::Value> = HashMap::new();
        for (k, v) in &table {
            match k.as_str() {
                "name" | "dark" | "extends" | "palette" | "syntax" | "icons" => {}
                _ => match v {
                    toml::Value::Table(t) => flatten(k, t, &mut entries),
                    _ => warnings.push(format!("`{k}`: unknown key")),
                },
            }
        }

        let syntax_table = match table.get("syntax") {
            None => None,
            Some(toml::Value::Table(t)) => Some(t),
            Some(_) => return Err("`syntax` must be a table".into()),
        };
        let mut r = Resolver {
            entries: &entries,
            palette: &palette,
            syntax: syntax_table,
            base,
            done: HashMap::new(),
            stack: Vec::new(),
        };
        let mut colors = Vec::with_capacity(KEYS.len());
        for key in KEYS {
            let c = if entries.contains_key(*key) {
                match r.key(key) {
                    Ok(c) => Some(c),
                    Err(e) => {
                        warnings.push(format!("`{key}`: {e}"));
                        None
                    }
                }
            } else {
                None
            };
            let c = c.or_else(|| {
                let i = KEYS.iter().position(|k| k == key).unwrap();
                base.map(|b| b.colors[i])
            });
            colors.push(c.unwrap_or_else(|| {
                warnings.push(format!("`{key}`: not set"));
                MISSING
            }));
        }
        glass_from_buttons(&mut colors, &entries);
        let mut unknown: Vec<&String> = entries
            .keys()
            .filter(|k| !KEYS.contains(&k.as_str()))
            .collect();
        unknown.sort();
        warnings.extend(unknown.into_iter().map(|k| format!("`{k}`: unknown key")));

        let mut syntax = base.map(|b| b.syntax.clone()).unwrap_or_default();
        if let Some(t) = syntax_table {
            for (k, v) in t {
                match r.syntax(v) {
                    Ok(s) => {
                        syntax.insert(k.clone(), s);
                    }
                    Err(e) => warnings.push(format!("`syntax.{k}`: {e}")),
                }
            }
        }

        let mut icons = base.map(|b| b.icons.clone()).unwrap_or_default();
        if let Some(t) = table.get("icons") {
            let toml::Value::Table(t) = t else {
                return Err("`icons` must be a table".into());
            };
            for (k, v) in t {
                let from = parse_rgb(k);
                let to = v.as_str().and_then(parse_rgb);
                match (from, to) {
                    (Some(from), Some(to)) => {
                        icons.retain(|(f, _)| *f != from);
                        icons.push((from, to));
                    }
                    _ => warnings.push(format!("`icons.{k}`: expected \"#rrggbb\" = \"#rrggbb\"")),
                }
            }
        }

        Ok((
            Theme {
                name,
                dark,
                colors: colors.into_boxed_slice(),
                syntax,
                icons,
                path: None,
            },
            warnings,
        ))
    }
}

/// Buttons are glass: a theme that colors them (`button.*`) but not
/// the glass (`glass.*`) gets glass of its buttons' colors, not its base's.
/// Pressed is lighter than hovered, in light themes too, as glass's is,
/// whichever way the theme's own goes.
fn glass_from_buttons(colors: &mut [Color], entries: &HashMap<String, toml::Value>) {
    const ALPHA: f32 = 0.7;
    let press = |c: Color, k: f32| {
        let m = |a: f32| a + (1.0 - a) * k;
        Color::rgba(m(c.r), m(c.g), m(c.b), c.a)
    };
    for (key, from, k, alpha) in [
        ("glass.background", "button.background", 0.0, ALPHA),
        ("glass.hover", "button.hover", 0.0, ALPHA),
        ("glass.pressed", "button.hover", 0.12, ALPHA),
        ("glass.default_pressed", "button.default_hover", 0.12, 1.0),
    ] {
        if !entries.contains_key(from) || entries.contains_key(key) {
            continue;
        }
        let at = |key: &str| super::Token::from_key(key).map(|t| t.0 as usize);
        if let (Some(to), Some(from)) = (at(key), at(from)) {
            let c = press(colors[from], k);
            colors[to] = c.with_alpha(c.a * alpha);
        }
    }
}

/// Plugins' syntax colors (D-1797046249): the keys an annotator draws in,
/// with a default for dark themes and one for light. A theme's own style
/// for a key wins, so the Color Scheme page edits them as any other
/// capture, and Restore Defaults goes back to the plugin's.
#[derive(Default)]
struct PluginSyntax {
    dark: HashMap<String, SyntaxStyle>,
    light: HashMap<String, SyntaxStyle>,
}

static PLUGIN_SYNTAX: std::sync::RwLock<Option<PluginSyntax>> = std::sync::RwLock::new(None);
/// Whether any are set: most lookups that miss a theme's own keys (the
/// prefix fallback's) then skip the lock.
static HAS_PLUGIN_SYNTAX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn plugin_syntax(dark: bool, name: &str) -> Option<SyntaxStyle> {
    if !HAS_PLUGIN_SYNTAX.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    let p = PLUGIN_SYNTAX.read().unwrap_or_else(|e| e.into_inner());
    let p = p.as_ref()?;
    if dark { &p.dark } else { &p.light }.get(name).copied()
}

fn plugin_syntax_names(dark: bool) -> Vec<String> {
    let p = PLUGIN_SYNTAX.read().unwrap_or_else(|e| e.into_inner());
    p.as_ref()
        .map(|p| {
            if dark { &p.dark } else { &p.light }
                .keys()
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Set plugins' syntax colors (D-1797046249), replacing any set before:
/// for each plugin (by name, for messages), its keys' styles for dark
/// themes and for light, written as a theme's `[syntax]` values
/// (`"#rrggbb"` or a style table). A key belongs to the first plugin that
/// gives it: another's value for it is left out, so one plugin can't
/// change another's colors. Returns what couldn't be read or was left
/// out, the rest still set. Callers bump the theme's generation
/// (`set_current`) so caches of drawn styles go.
pub fn set_plugin_syntax(sets: &[(&str, &toml::Table, &toml::Table)]) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut out = PluginSyntax::default();
    let (entries, palette) = (HashMap::new(), HashMap::new());
    let mut owners: HashMap<&str, &str> = HashMap::new();
    for (plugin, dark, light) in sets {
        for k in dark.keys().chain(light.keys()) {
            if let Some(owner) = owners.get(k.as_str())
                && owner != plugin
            {
                warnings.push(format!("{plugin}: `{k}` is {owner}'s, left out"));
            }
        }
        for k in dark.keys().chain(light.keys()) {
            owners.entry(k.as_str()).or_insert(*plugin);
        }
        for (table, into) in [(dark, &mut out.dark), (light, &mut out.light)] {
            let mut r = Resolver {
                entries: &entries,
                palette: &palette,
                syntax: Some(table),
                base: None,
                done: HashMap::new(),
                stack: Vec::new(),
            };
            for (k, v) in table.iter() {
                if owners.get(k.as_str()) != Some(plugin) {
                    continue;
                }
                match r.syntax(v) {
                    Ok(Some(s)) => {
                        into.insert(k.clone(), s);
                    }
                    Ok(None) => {}
                    Err(e) => warnings.push(format!("{plugin}: `{k}`: {e}")),
                }
            }
        }
    }
    let any = !out.dark.is_empty() || !out.light.is_empty();
    *PLUGIN_SYNTAX.write().unwrap_or_else(|e| e.into_inner()) = Some(out);
    HAS_PLUGIN_SYNTAX.store(any, std::sync::atomic::Ordering::Release);
    warnings
}

/// An unset key in a theme with nothing to extend: loud, so it's noticed.
const MISSING: Color = Color::rgba(1.0, 0.0, 1.0, 1.0);

fn flatten(prefix: &str, t: &toml::Table, out: &mut HashMap<String, toml::Value>) {
    for (k, v) in t {
        let key = format!("{prefix}.{k}");
        match v {
            // `{ color = .., alpha = .. }` is a value, not a section.
            toml::Value::Table(inner) if !inner.contains_key("color") => flatten(&key, inner, out),
            _ => {
                out.insert(key, v.clone());
            }
        }
    }
}

struct Resolver<'a> {
    entries: &'a HashMap<String, toml::Value>,
    palette: &'a HashMap<String, toml::Value>,
    syntax: Option<&'a toml::Table>,
    base: Option<&'a Theme>,
    done: HashMap<String, Color>,
    stack: Vec<String>,
}

impl Resolver<'_> {
    /// A colour key's colour: this file's value, else the base theme's.
    fn key(&mut self, key: &str) -> Result<Color, String> {
        if let Some(c) = self.done.get(key) {
            return Ok(*c);
        }
        if self.stack.iter().any(|k| k == key) {
            return Err(format!(
                "refers to itself (through {})",
                self.stack.join(" → ")
            ));
        }
        let c = match self.entries.get(key) {
            Some(v) => {
                self.stack.push(key.to_string());
                let c = self.value(&v.clone());
                self.stack.pop();
                c?
            }
            None => {
                let i = KEYS
                    .iter()
                    .position(|k| *k == key)
                    .ok_or_else(|| format!("no color named \"{key}\""))?;
                match self.base {
                    Some(b) => b.colors[i],
                    None => return Err(format!("\"{key}\" isn't set")),
                }
            }
        };
        self.done.insert(key.to_string(), c);
        Ok(c)
    }

    /// A value: `"#rrggbb[aa]"`, `"rgba(r, g, b, a)"`, a palette name, a
    /// colour key, or `{ color = .., alpha = .. }`.
    fn value(&mut self, v: &toml::Value) -> Result<Color, String> {
        match v {
            toml::Value::String(s) => self.string(s),
            toml::Value::Table(t) => {
                let c = match t.get("color") {
                    Some(toml::Value::String(s)) => self.string(s)?,
                    _ => return Err("expected `color = \"…\"`".into()),
                };
                match t.get("alpha") {
                    None => Ok(c),
                    Some(a) => {
                        let a = a
                            .as_float()
                            .or(a.as_integer().map(|i| i as f64))
                            .filter(|a| (0.0..=1.0).contains(a))
                            .ok_or("`alpha` must be between 0 and 1")?;
                        Ok(c.with_alpha(a as f32))
                    }
                }
            }
            _ => Err("expected a color (\"#rrggbb\")".into()),
        }
    }

    fn string(&mut self, s: &str) -> Result<Color, String> {
        let s = s.trim();
        if s.starts_with('#') || s.starts_with("rgba(") || s.starts_with("rgb(") {
            return parse_color(s).ok_or_else(|| format!("\"{s}\" isn't a color"));
        }
        if let Some(name) = s.strip_prefix("syntax.") {
            return self.syntax_color(name);
        }
        if let Some(p) = self.palette.get(s) {
            let key = format!("palette.{s}");
            if self.stack.contains(&key) {
                return Err(format!("palette \"{s}\" refers to itself"));
            }
            self.stack.push(key);
            let c = self.value(&p.clone());
            self.stack.pop();
            return c;
        }
        self.key(s)
    }

    /// `"syntax.keyword"`: a capture's colour, this file's or the base's.
    fn syntax_color(&mut self, name: &str) -> Result<Color, String> {
        let key = format!("syntax.{name}");
        if self.stack.contains(&key) {
            return Err(format!("\"{key}\" refers to itself"));
        }
        let style = match self.syntax.and_then(|t| t.get(name)) {
            Some(v) => {
                self.stack.push(key.clone());
                let s = self.syntax(&v.clone());
                self.stack.pop();
                s?
            }
            None => self.base.and_then(|b| b.syntax(name)).flatten(),
        };
        style
            .and_then(|s| s.color)
            .ok_or_else(|| format!("\"{key}\" has no color"))
    }

    fn syntax(&mut self, v: &toml::Value) -> Result<Option<SyntaxStyle>, String> {
        match v {
            toml::Value::String(s) => Ok(Some(SyntaxStyle {
                color: Some(self.string(s)?),
                ..SyntaxStyle::default()
            })),
            toml::Value::Table(t) => {
                let flag = |k: &str| -> Result<bool, String> {
                    match t.get(k) {
                        None => Ok(false),
                        Some(toml::Value::Boolean(b)) => Ok(*b),
                        Some(_) => Err(format!("`{k}` must be true or false")),
                    }
                };
                let style = SyntaxStyle {
                    color: match t.get("color") {
                        None => None,
                        Some(c) => Some(self.value(c)?),
                    },
                    bold: flag("bold")?,
                    italic: flag("italic")?,
                    underline: flag("underline")?,
                    strikethrough: flag("strikethrough")?,
                };
                for k in t.keys() {
                    if !matches!(
                        k.as_str(),
                        "color" | "alpha" | "bold" | "italic" | "underline" | "strikethrough"
                    ) {
                        return Err(format!("unknown style `{k}`"));
                    }
                }
                // Alpha applies to the colour: `{ color = .., alpha = .. }`.
                let style = match (style.color, t.get("alpha")) {
                    (Some(_), Some(_)) => SyntaxStyle {
                        color: Some(self.value(v)?),
                        ..style
                    },
                    _ => style,
                };
                Ok((style != SyntaxStyle::default()).then_some(style))
            }
            _ => Err("expected a color or a style table".into()),
        }
    }
}

/// `#rrggbb`, `#rrggbbaa`, `#rgb`, `rgb(r, g, b)` or `rgba(r, g, b, a)`
/// (r, g, b 0–255; a 0–1).
pub fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        if !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            3 => {
                let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
                Some(Color::hex(((r * 17) << 16) | ((g * 17) << 8) | (b * 17)))
            }
            6 => Some(Color::hex(v)),
            8 => Some(Color::hex(v >> 8).with_alpha((v & 0xff) as f32 / 255.0)),
            _ => None,
        };
    }
    let (inner, n) = if let Some(r) = s.strip_prefix("rgba(") {
        (r.strip_suffix(')')?, 4)
    } else {
        (s.strip_prefix("rgb(")?.strip_suffix(')')?, 3)
    };
    let parts: Vec<f32> = inner
        .split(',')
        .map(|p| p.trim().parse::<f32>().ok())
        .collect::<Option<_>>()?;
    if parts.len() != n || parts[..3].iter().any(|c| !(0.0..=255.0).contains(c)) {
        return None;
    }
    let a = if n == 4 { parts[3] } else { 1.0 };
    if !(0.0..=1.0).contains(&a) {
        return None;
    }
    Some(Color::rgba(
        parts[0] / 255.0,
        parts[1] / 255.0,
        parts[2] / 255.0,
        a,
    ))
}

fn parse_rgb(s: &str) -> Option<u32> {
    let h = s.trim().strip_prefix('#')?;
    (h.len() == 6)
        .then(|| u32::from_str_radix(h, 16).ok())
        .flatten()
}

const BUILTIN_SOURCES: &[(&str, &str)] = &[
    ("Dark", include_str!("../../themes/dark.toml")),
    ("Light", include_str!("../../themes/light.toml")),
    // S21: IntelliJ's other bundled themes, each extending one above.
    ("Darcula", include_str!("../../themes/darcula.toml")),
    (
        "IntelliJ Light",
        include_str!("../../themes/intellij_light.toml"),
    ),
    (
        "High Contrast",
        include_str!("../../themes/high_contrast.toml"),
    ),
];

/// Accessibility's adjustments (S21), laid over whichever theme is
/// chosen: its dark or light version.
const RED_GREEN: (&str, &str) = (
    include_str!("../../themes/overlays/red_green_dark.toml"),
    include_str!("../../themes/overlays/red_green_light.toml"),
);
const CONTRAST_SCROLLBARS: (&str, &str) = (
    include_str!("../../themes/overlays/contrast_scrollbars_dark.toml"),
    include_str!("../../themes/overlays/contrast_scrollbars_light.toml"),
);

/// `base` with the accessibility adjustments asked for laid over it:
/// colours for red-green vision deficiency, and contrast scrollbars.
/// Still named as `base` is.
pub fn adjusted(base: Theme, red_green: bool, contrast_scrollbars: bool) -> Theme {
    let mut t = base;
    for (on, (dark, light)) in [
        (red_green, RED_GREEN),
        (contrast_scrollbars, CONTRAST_SCROLLBARS),
    ] {
        if !on {
            continue;
        }
        let src = if t.dark { dark } else { light };
        // `extends` names a theme the closure gives: the one so far.
        let src = format!("extends = \"base\"\n{src}");
        let parsed = Theme::parse(&src, &t.name, |n| (n == "base").then_some(&t));
        match parsed {
            Ok((mut next, _)) => {
                next.name = t.name.clone();
                next.path = t.path.clone();
                t = next;
            }
            Err(e) => debug_assert!(false, "accessibility overlay: {e}"),
        }
    }
    t
}

/// The built-in themes (Dark first), parsed once.
pub fn builtins() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        let mut out: Vec<Theme> = Vec::new();
        for (name, src) in BUILTIN_SOURCES {
            let (t, warnings) = Theme::parse(src, name, |n| out.iter().find(|t| t.name == n))
                .unwrap_or_else(|e| panic!("built-in theme {name}: {e}"));
            debug_assert!(warnings.is_empty(), "built-in theme {name}: {warnings:?}");
            out.push(t);
        }
        out
    })
}

/// A built-in theme by name.
pub fn builtin(name: &str) -> Option<&'static Theme> {
    builtins().iter().find(|t| t.name == name)
}

pub(super) fn default_theme() -> &'static Theme {
    &builtins()[0]
}

/// The themes in `dir` (`*.toml`), in name order. A theme may extend a
/// built-in or another theme in the folder. Each comes with its warnings;
/// files that couldn't load are errors.
pub fn load_dir(dir: &Path) -> (Vec<(Theme, Vec<String>)>, Vec<ThemeError>) {
    let mut files: Vec<(PathBuf, String)> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .filter_map(|p| std::fs::read_to_string(&p).ok().map(|s| (p, s)))
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort();
    let mut loaded: Vec<(Theme, Vec<String>)> = Vec::new();
    let mut errors: Vec<ThemeError> = Vec::new();
    // Passes, so a theme may extend one that sorts after it.
    loop {
        let before = files.len();
        let mut failed = Vec::new();
        for (path, src) in std::mem::take(&mut files) {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let found = Theme::parse(&src, &stem, |n| {
                loaded
                    .iter()
                    .map(|(t, _)| t)
                    .find(|t| t.name == n)
                    .or_else(|| builtin(n))
            });
            match found {
                Ok((mut t, w)) => {
                    t.path = Some(path);
                    loaded.push((t, w));
                }
                Err(e) => failed.push((path, src, e)),
            }
        }
        if failed.is_empty() || failed.len() == before {
            errors.extend(failed.into_iter().map(|(path, _, message)| ThemeError {
                path: Some(path),
                message,
            }));
            break;
        }
        files = failed.into_iter().map(|(p, s, _)| (p, s)).collect();
    }
    (loaded, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_sets_every_key_without_warnings() {
        // Dark and Light set every key; the others (S21) extend them.
        for (name, src) in BUILTIN_SOURCES {
            let (_, warnings) = Theme::parse(src, name, builtin).unwrap();
            assert!(warnings.is_empty(), "{name}: {warnings:#?}");
        }
        assert_eq!(
            builtins()
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            [
                "Dark",
                "Light",
                "Darcula",
                "IntelliJ Light",
                "High Contrast"
            ]
        );
        assert!(builtin("High Contrast").unwrap().dark && !builtin("IntelliJ Light").unwrap().dark);
        // The accessibility overlays parse over both kinds, warning-free.
        for (dark, light) in [RED_GREEN, CONTRAST_SCROLLBARS] {
            for (src, base) in [(dark, "Dark"), (light, "Light")] {
                let src = format!("extends = \"{base}\"\n{src}");
                let (_, w) = Theme::parse(&src, "x", builtin).unwrap();
                assert!(w.is_empty(), "{w:#?}");
            }
        }
        assert_eq!(builtins()[0].name, "Dark");
        assert!(builtins()[0].dark);
        assert!(!builtin("Light").unwrap().dark);
    }

    /// Accessibility's adjustments (S21): laid over the theme, its name
    /// kept; added's green becomes blue, the scrollbars stronger.
    #[test]
    fn adjustments_lay_over_the_theme() {
        use super::super::{SCROLLBAR, VCS_ADDED};
        let dark = builtin("Dark").unwrap().clone();
        let same = adjusted(dark.clone(), false, false);
        assert_eq!(same.colors, dark.colors);
        let t = adjusted(dark.clone(), true, true);
        assert_eq!(t.name, "Dark");
        assert_eq!(t.colors[VCS_ADDED.0 as usize], Color::hex(0x5a9bd8));
        assert_ne!(
            t.colors[SCROLLBAR.0 as usize],
            dark.colors[SCROLLBAR.0 as usize]
        );
        let light = adjusted(builtin("Light").unwrap().clone(), true, false);
        assert_eq!(light.colors[VCS_ADDED.0 as usize], Color::hex(0x0b5cad));
    }

    #[test]
    fn colours_parse_exactly() {
        assert_eq!(parse_color("#1b1c1e"), Some(Color::hex(0x1b1c1e)));
        assert_eq!(
            parse_color("#ffffff17"),
            Some(Color::rgba(1.0, 1.0, 1.0, 0x17 as f32 / 255.0))
        );
        assert_eq!(
            parse_color("rgba(255, 255, 255, 0.12)"),
            Some(Color::rgba(1.0, 1.0, 1.0, 0.12))
        );
        assert_eq!(parse_color("#fff"), Some(Color::hex(0xffffff)));
        assert_eq!(parse_color("rgb(0, 0, 0)"), Some(Color::hex(0)));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("rgba(0, 0, 0, 2)"), None);
        assert_eq!(parse_color("blue"), None);
    }

    #[test]
    fn extends_references_palette_and_alpha() {
        let dark = builtin("Dark").unwrap();
        let src = r##"
            name = "Mine"
            extends = "Dark"
            [palette]
            brand = "#102030"
            [ui]
            background = "brand"
            panel = "ui.background"
            accent = { color = "brand", alpha = 0.5 }
            [syntax]
            keyword = { color = "#ff0000", bold = true }
            "markup.heading" = {}
            [icons]
            "#ced0d6" = "#000000"
        "##;
        let (t, w) = Theme::parse(src, "x", builtin).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(t.name, "Mine");
        assert!(t.dark, "inherited");
        let get = |tok: super::super::Token| t.colors[tok.0 as usize];
        assert_eq!(get(super::super::BG), Color::hex(0x102030));
        assert_eq!(get(super::super::PANEL), Color::hex(0x102030));
        assert_eq!(
            get(super::super::ACCENT),
            Color::hex(0x102030).with_alpha(0.5)
        );
        // Unset: the base's.
        assert_eq!(
            get(super::super::UI_TEXT),
            dark.colors[super::super::UI_TEXT.0 as usize]
        );
        let kw = t.syntax("keyword").unwrap().unwrap();
        assert_eq!(kw.color, Some(Color::hex(0xff0000)));
        assert!(kw.bold);
        assert_eq!(t.syntax("markup.heading"), Some(None));
        assert_eq!(t.syntax("string"), dark.syntax("string"));
        assert!(t.icons.contains(&(0xced0d6, 0x000000)));
    }

    /// Buttons are glass: a theme's button colors tint it, unless it
    /// sets the glass's own.
    #[test]
    fn a_themes_button_colors_tint_its_glass() {
        let parse = |src: &str| Theme::parse(src, "x", builtin).unwrap().0;
        let dark = parse("extends = \"Dark\"");
        let t =
            parse("extends = \"Dark\"\n[button]\nbackground = \"#804020\"\nhover = \"#905030\"");
        let at = |t: &Theme, key: &str| t.color(key).unwrap();
        let (glass, button) = (at(&t, "glass.background"), at(&t, "button.background"));
        assert_eq!((glass.r, glass.g, glass.b), (button.r, button.g, button.b));
        assert!(glass.a < 1.0);
        let light =
            parse("extends = \"Light\"\n[button]\nbackground = \"#804020\"\nhover = \"#905030\"");
        for t in [&t, &light] {
            let (hover, pressed) = (at(t, "glass.hover"), at(t, "glass.pressed"));
            assert!(pressed.r > hover.r, "lighter pressed, in either");
        }
        let key = "glass.default_pressed";
        assert_eq!(at(&t, key), at(&dark, key), "its base's where it set none");
        let own = parse(
            "extends = \"Dark\"\n[button]\nbackground = \"#804020\"\n[glass]\nbackground = \"#102030\"",
        );
        assert_eq!(at(&own, "glass.background"), Color::hex(0x102030));
    }

    #[test]
    fn problems_are_warnings_and_the_rest_loads() {
        let src = r##"
            extends = "Dark"
            [ui]
            background = "#nothex"
            text = "ui.nothing"
            frobnicate = "#000000"
            selection = "ui.selection_inactive"
            selection_inactive = "ui.selection"
        "##;
        let (t, w) = Theme::parse(src, "fallback", builtin).unwrap();
        assert_eq!(t.name, "fallback");
        let all = w.join("\n");
        assert!(all.contains("ui.background"), "{all}");
        assert!(all.contains("ui.text"), "{all}");
        assert!(all.contains("ui.frobnicate`: unknown key"), "{all}");
        assert!(all.contains("refers to itself"), "{all}");
        // A bad value keeps the base's.
        let dark = builtin("Dark").unwrap();
        assert_eq!(t.colors[0], dark.colors[0]);
        // Unknown base, bad TOML: errors.
        assert!(Theme::parse("extends = \"Nope\"", "x", builtin).is_err());
        assert!(Theme::parse("[ui", "x", builtin).is_err());
    }

    #[test]
    fn a_folder_of_themes_may_extend_each_other() {
        let d = std::env::temp_dir().join(format!("oxide-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // `a` extends `b`, which sorts after it.
        std::fs::write(
            d.join("a.toml"),
            "name = \"A\"\nextends = \"B\"\n[ui]\ntext = \"#010101\"\n",
        )
        .unwrap();
        std::fs::write(
            d.join("b.toml"),
            "name = \"B\"\nextends = \"Light\"\n[ui]\nbackground = \"#020202\"\n",
        )
        .unwrap();
        std::fs::write(d.join("broken.toml"), "name = \n").unwrap();
        std::fs::write(d.join("notes.txt"), "ignored").unwrap();
        let (themes, errors) = load_dir(&d);
        let names: Vec<_> = themes.iter().map(|(t, _)| t.name.as_str()).collect();
        assert_eq!(names, ["B", "A"]);
        let a = &themes[1].0;
        assert!(!a.dark, "from Light, through B");
        assert_eq!(a.colors[super::super::BG.0 as usize], Color::hex(0x020202));
        assert_eq!(a.path.as_deref(), Some(d.join("a.toml").as_path()));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("broken.toml"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Plugins' colors (D-1797046249): each theme kind gets its own
    /// default, listed among the theme's captures; a theme's own style for
    /// the key wins; bad values are reported, the rest kept.
    #[test]
    fn plugin_syntax_is_a_default_under_the_theme() {
        let dark: toml::Table =
            "\"test-plugin.a\" = \"#112233\"\n\"test-plugin.b\" = { color = \"#445566\", bold = true }\n\"test-plugin.bad\" = 3"
                .parse()
                .unwrap();
        let light: toml::Table = "\"test-plugin.a\" = \"#ddeeff\"".parse().unwrap();
        // Another plugin giving one of its keys again: left out.
        let other: toml::Table = "\"test-plugin.a\" = \"#ffffff\"".parse().unwrap();
        let w = set_plugin_syntax(&[
            ("test-plugin", &dark, &light),
            ("test", &other, &toml::Table::new()),
        ]);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w.iter().any(|w| w.contains("test-plugin's")), "{w:?}");
        let d = builtin("Dark").unwrap();
        let l = builtin("Light").unwrap();
        let color = |t: &Theme, k: &str| t.syntax(k).flatten().and_then(|s| s.color);
        assert_eq!(color(d, "test-plugin.a"), parse_color("#112233"));
        assert!(d.syntax("test-plugin.b").flatten().unwrap().bold);
        assert_eq!(color(l, "test-plugin.a"), parse_color("#ddeeff"));
        assert_eq!(l.syntax("test-plugin.b"), None);
        assert!(d.syntax_names().contains(&"test-plugin.b".to_string()));
        // The theme's own wins.
        let (own, _) = Theme::parse(
            "extends = \"Dark\"\n[syntax]\n\"test-plugin.a\" = \"#000000\"",
            "x",
            builtin,
        )
        .unwrap();
        assert_eq!(color(&own, "test-plugin.a"), parse_color("#000000"));
        assert_eq!(
            own.syntax_names()
                .iter()
                .filter(|n| *n == "test-plugin.a")
                .count(),
            1
        );
    }
}
