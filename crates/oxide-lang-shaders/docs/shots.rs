// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[Screenshot {
    page: "shader-preview",
    name: "shader-preview",
    light: include_bytes!("images/shader-preview.light.png"),
    dark: include_bytes!("images/shader-preview.dark.png"),
    video: Some("crates/oxide-lang-shaders/docs/images"),
}];
