//! Colors and metrics. Approximates the JetBrains Darcula theme until we can
//! import `.theme.json` files (PLAN §2.7).

use oxide_render::Color;

/// The editor, its gutter and the tool windows share one colour (D-119).
pub const BG: Color = Color::hex(0x1b1c1e);
/// The window's chrome around the islands (D-108): a little lighter than
/// them (D-119).
pub const SHELL: Color = Color::hex(0x26282b);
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
/// Tool windows and their lists: the editor's colour (D-119).
pub const PANEL: Color = BG;
/// Popups, tooltips and fields over panels: lifted off them (IntelliJ New
/// UI dark's panel colour, D-113).
pub const POPUP: Color = Color::hex(0x2b2d30);
pub const GUTTER: Color = BG;
pub const CURRENT_LINE: Color = Color::hex(0x232428);
pub const BORDER: Color = Color::hex(0x515658);
pub const TEXT: Color = Color::hex(0xa9b7c6);
pub const TEXT_MUTED: Color = Color::hex(0x808080);
/// UI text in trees and lists (IntelliJ's New UI: neutral, not the
/// editor's blue-grey), and its secondary text (D-112).
pub const UI_TEXT: Color = Color::hex(0xdfe1e5);
pub const UI_TEXT_SECONDARY: Color = Color::hex(0x868a91);
pub const LINE_NUMBER: Color = Color::hex(0x606366);
pub const KEYWORD: Color = Color::hex(0xcc7832);
pub const STRING: Color = Color::hex(0x6a8759);
pub const NUMBER: Color = Color::hex(0x6897bb);
pub const COMMENT: Color = Color::hex(0x808080);
pub const FUNCTION: Color = Color::hex(0xffc66d);
pub const TYPE: Color = Color::hex(0x769aa5);
/// Selection with keyboard focus.
pub const SELECTION: Color = Color::hex(0x2f65ca);
/// Selection without keyboard focus.
pub const SELECTION_INACTIVE: Color = Color::hex(0x0d293e);
/// The editor's selection while it or its window doesn't have the focus:
/// RustRover's grey (D-247).
pub const EDITOR_SELECTION_INACTIVE: Color = Color::hex(0x4c4f56);
/// Speed-search match background.
pub const SEARCH_MATCH: Color = Color::hex(0x32593d);
pub const SEARCH_NO_MATCH: Color = Color::hex(0x743a3a);
/// Focus: a focused control's 2 px border (D-276).
pub const FOCUS_RING: Color = Color::hex(0x3771e1);
/// A control's 1 px border at rest (D-276).
pub const CONTROL_BORDER: Color = Color::hex(0x4e5157);
pub const CARET: Color = Color::hex(0xbbbbbb);
pub const DIRECTORY: Color = Color::hex(0x87939a);

/// UI font stack and size (logical px).
/// Inter (bundled, D-135), as IntelliJ's New UI; the system's otherwise.
pub const UI_FONT: &str = "Inter, system-ui, Helvetica Neue, sans-serif";
pub const UI_FONT_SIZE: f32 = 13.0;
pub const MONO_FONT: &str = "JetBrains Mono, Menlo, monospace";
