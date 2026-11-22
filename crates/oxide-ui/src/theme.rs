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
/// Speed-search match background.
pub const SEARCH_MATCH: Color = Color::hex(0x32593d);
pub const SEARCH_NO_MATCH: Color = Color::hex(0x743a3a);
pub const FOCUS_RING: Color = Color::hex(0x3d6185);
pub const CARET: Color = Color::hex(0xbbbbbb);
pub const DIRECTORY: Color = Color::hex(0x87939a);

/// UI font stack and size (logical px).
/// Inter (bundled, D-135), as IntelliJ's New UI; the system's otherwise.
pub const UI_FONT: &str = "Inter, system-ui, Helvetica Neue, sans-serif";
pub const UI_FONT_SIZE: f32 = 13.0;
pub const MONO_FONT: &str = "JetBrains Mono, Menlo, monospace";
