// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[Screenshot {
    page: "lang-plantuml",
    name: "plantuml-preview",
    light: include_bytes!("images/plantuml-preview.light.png"),
    dark: include_bytes!("images/plantuml-preview.dark.png"),
    video: None,
}];
