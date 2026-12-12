//! Themes (D-339, ADR 0017): colours from TOML theme files, switched live,
//! and the frame's metrics.
//!
//! A colour is a [`Token`] (`theme::UI_TEXT`): an index into the current
//! theme, read with `get()` when drawing. Widgets that keep a colour keep a
//! [`Paint`], a token or a fixed colour, so a theme switch reaches them.

mod file;
pub mod motion;
mod tokens;

pub use file::{Theme, ThemeError, adjusted, builtin, builtins, load_dir, set_plugin_syntax};
pub use tokens::*;

use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use oxide_render::Color;

/// A themed colour: an index into the current theme's colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token(pub(crate) u16);

impl Token {
    /// Its colour in the current theme.
    #[inline]
    pub fn get(self) -> Color {
        current().colors[self.0 as usize]
    }

    /// Its colour at another alpha.
    #[inline]
    pub fn with_alpha(self, a: f32) -> Color {
        self.get().with_alpha(a)
    }

    /// Its key in theme files (`ui.text`).
    pub fn key(self) -> &'static str {
        KEYS[self.0 as usize]
    }

    /// The token for a key.
    pub fn from_key(key: &str) -> Option<Token> {
        KEYS.iter().position(|k| *k == key).map(|i| Token(i as u16))
    }
}

/// A colour a widget keeps: a theme token (follows theme switches) or a
/// fixed colour. No `From<Color>`: a fixed colour is a choice (`Paint::Fixed`),
/// so a token isn't frozen by accident.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Theme(Token),
    /// A theme colour at another alpha (a blur's tint).
    Faded(Token, f32),
    Fixed(Color),
}

impl Paint {
    #[inline]
    pub fn get(self) -> Color {
        match self {
            Paint::Theme(t) => t.get(),
            Paint::Faded(t, a) => t.with_alpha(a),
            Paint::Fixed(c) => c,
        }
    }
}

impl From<Token> for Paint {
    fn from(t: Token) -> Self {
        Paint::Theme(t)
    }
}

static CURRENT: AtomicPtr<Theme> = AtomicPtr::new(std::ptr::null_mut());
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The current theme (the built-in Dark until one is set).
#[inline]
pub fn current() -> &'static Theme {
    let p = CURRENT.load(Ordering::Acquire);
    if p.is_null() {
        // From now on one load: the built-in lives as long as the program.
        let d = file::default_theme();
        let _ = CURRENT.compare_exchange(
            std::ptr::null_mut(),
            d as *const Theme as *mut Theme,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        d
    } else {
        // SAFETY: set only from `set_current`, which leaks a `Box`: the
        // pointee lives for the rest of the program.
        unsafe { &*p }
    }
}

/// Make `theme` current. Themes are kept for the program's life (a switch
/// leaks a few KB), so `current()` can hand out `&'static`. Widgets learn
/// of it through `WidgetTree::theme_changed`.
pub fn set_current(theme: Theme) {
    oxide_render::set_icon_palette(theme.icons.clone());
    let p = Box::into_raw(Box::new(theme));
    CURRENT.store(p, Ordering::Release);
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Bumped by every `set_current`: a key for caches of themed drawing.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Whether the current theme is dark (the window's appearance follows).
pub fn is_dark() -> bool {
    current().dark
}

/// The style of a syntax capture in the current theme (see
/// `Theme::syntax`).
pub fn syntax(name: &str) -> Option<Option<SyntaxStyle>> {
    current().syntax(name)
}

/// A syntax capture's colour in the current theme, falling back by prefix
/// (`function.method` → `function`).
pub fn syntax_color(name: &str) -> Option<Color> {
    let mut n = name;
    loop {
        if let Some(s) = syntax(n) {
            return s.and_then(|s| s.color);
        }
        n = &n[..n.rfind('.')?];
    }
}

/// A syntax capture's colour, or the editor's text colour: for UI that
/// shows code's colours outside the editor (completion kinds, symbols).
pub fn syntax_fg(name: &str) -> Color {
    syntax_color(name).unwrap_or_else(|| TEXT.get())
}

pub use file::SyntaxStyle;

/// Islands: rounded panels on the shell, this far apart (logical px).
/// IntelliJ's `Island.arc` is 20, a diameter: a 10 px radius (D-134).
pub const ISLAND_RADIUS: f32 = 10.0;
pub const ISLAND_GAP: f32 = 6.0;

thread_local! {
    /// The UI thread's density: only it lays out and draws (and each test
    /// thread has its own).
    static COMPACT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Compact mode (IntelliJ's `UISettings.compactMode`, D-188): smaller
/// chrome, toolbar buttons, icons and rows.
pub fn set_compact(on: bool) {
    COMPACT.with(|c| c.set(on));
}

pub fn compact() -> bool {
    COMPACT.with(|c| c.get())
}

/// The frame's sizes (logical px), IntelliJ's Islands Dark theme's, in its
/// default and compact densities (D-188). Islands Dark overrides the New
/// UI's (`expUI_dark`), which override Darcula's, which override the
/// platform's defaults (`JBUI.CurrentTheme`); a `.compact` key replaces
/// its plain one in compact mode (`LafManagerImpl`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// The window header (title bar band): `CustomHeader.kt`'s
    /// `HEADER_HEIGHT_NORMAL` / `_COMPACT`.
    pub header: f32,
    /// A tool window stripe button (`StripeToolbar.Button.size`: Islands
    /// 37×40; Darcula's `size.compact` 32×32). The stripe is as wide.
    pub stripe_button: (f32, f32),
    /// Its icon (`StripeToolbar.Button.iconSize`: 20; compact 16).
    pub stripe_icon: f32,
    /// The highlight's inset in a left stripe's button, top, left, bottom,
    /// right (`leftStripeIcon.padding`: 5,5,5,2; compact 4,5,4,3); a right
    /// stripe's is mirrored.
    pub stripe_inset: (f32, f32, f32, f32),
    /// The highlight's corner radius (`Button.ToolWindow.arc` 12, compact
    /// 8: diameters).
    pub stripe_radius: f32,
    /// A main toolbar (header) button, square (`MainToolbar.Button.size`
    /// 30; compact 26), and its icon (`iconSize` 20; compact 16).
    pub toolbar_button: f32,
    pub toolbar_icon: f32,
    /// The run widget's height and its buttons' width
    /// (`RunWidget.toolbarHeight`, `actionButtonWidth`: 30; compact 26).
    pub run_widget: f32,
    /// Hover and press backgrounds in the header (`MainToolbar.Dropdown`'s
    /// arc 12; `MainToolbar.Button.arc.compact` 8: diameters).
    pub toolbar_radius: f32,
    /// Between islands, and half of it around them (`Island.borderWidth`
    /// 6; compact 4).
    pub island_gap: f32,
    /// Islands' corners (`Island.arc` 20; compact 16: diameters).
    pub island_radius: f32,
    /// Tree rows (`Tree.rowHeight` 24; compact 22).
    pub tree_row: f32,
}

const DEFAULT: Metrics = Metrics {
    header: 40.0,
    stripe_button: (37.0, 40.0),
    stripe_icon: 20.0,
    stripe_inset: (5.0, 5.0, 5.0, 2.0),
    stripe_radius: 6.0,
    toolbar_button: 30.0,
    toolbar_icon: 20.0,
    run_widget: 30.0,
    toolbar_radius: 6.0,
    island_gap: ISLAND_GAP,
    island_radius: ISLAND_RADIUS,
    tree_row: 24.0,
};

const COMPACT_METRICS: Metrics = Metrics {
    header: 32.0,
    stripe_button: (32.0, 32.0),
    stripe_icon: 16.0,
    stripe_inset: (4.0, 5.0, 4.0, 3.0),
    stripe_radius: 4.0,
    toolbar_button: 26.0,
    toolbar_icon: 16.0,
    run_widget: 26.0,
    toolbar_radius: 4.0,
    island_gap: 4.0,
    island_radius: 8.0,
    tree_row: 22.0,
};

/// The sizes for the current density.
pub fn metrics() -> Metrics {
    if compact() { COMPACT_METRICS } else { DEFAULT }
}
/// UI font stack and size (logical px).
/// Inter (bundled, D-135), as IntelliJ's New UI; the system's otherwise.
pub const UI_FONT: &str = "Inter, system-ui, Helvetica Neue, sans-serif";

static UI_FONT_NOW: std::sync::RwLock<&'static str> = std::sync::RwLock::new(UI_FONT);

/// The UI font stack in use (D-591): the user's family before
/// [`UI_FONT`], or that alone.
pub fn ui_font() -> &'static str {
    *UI_FONT_NOW.read().unwrap()
}

/// Use `family` for the UI (empty: Inter, the default) before the usual
/// stack. Each family's stack is made once and kept (they're few).
/// Returns whether it changed (the windows' text shapes again then:
/// `WidgetTree::theme_changed`).
pub fn set_ui_font(family: &str) -> bool {
    static MADE: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let stack: &'static str = if family.trim().is_empty() {
        UI_FONT
    } else {
        let want = ui_font_stack(family);
        let mut made = MADE.lock().unwrap();
        match made.iter().find(|s| **s == want) {
            Some(s) => s,
            None => {
                let s: &'static str = Box::leak(want.into_boxed_str());
                made.push(s);
                s
            }
        }
    };
    let mut now = UI_FONT_NOW.write().unwrap();
    let changed = *now != stack;
    *now = stack;
    changed
}

/// The UI font stack for `family` (empty: the default).
fn ui_font_stack(family: &str) -> String {
    if family.trim().is_empty() {
        UI_FONT.to_string()
    } else {
        format!("{}, {UI_FONT}", family.trim())
    }
}

/// Whether `family` is a UI font stack (any [`set_ui_font`] made), not
/// one a widget chose (code's monospace).
pub fn is_ui_font(family: &str) -> bool {
    family.ends_with(UI_FONT)
}

/// The system's appearance (D-591): dark, light, or unknown (`None`),
/// as the host last heard from the OS.
static SYSTEM_DARK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn system_dark() -> Option<bool> {
    match SYSTEM_DARK.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

pub fn set_system_dark(dark: bool) {
    SYSTEM_DARK.store(
        if dark { 1 } else { 2 },
        std::sync::atomic::Ordering::Relaxed,
    );
}
pub const UI_FONT_SIZE: f32 = 13.0;
pub const MONO_FONT: &str = "JetBrains Mono, Menlo, monospace";

#[cfg(test)]
mod ui_font_tests {
    use super::*;

    /// The UI font (D-591): the user's family before the usual stack,
    /// recognised as a UI stack (code's monospace isn't). Pure, so tests
    /// running beside it keep the default.
    #[test]
    fn ui_font_stacks() {
        let s = ui_font_stack(" Menlo ");
        assert_eq!(s, format!("Menlo, {UI_FONT}"));
        assert!(is_ui_font(&s) && is_ui_font(UI_FONT) && !is_ui_font(MONO_FONT));
        assert_eq!(ui_font_stack(""), UI_FONT);
    }
}
