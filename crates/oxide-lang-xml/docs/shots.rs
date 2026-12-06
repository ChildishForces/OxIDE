// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[Screenshot {
    page: "lang-xml",
    name: "xml-completion",
    light: include_bytes!("images/xml-completion.light.png"),
    dark: include_bytes!("images/xml-completion.dark.png"),
    video: None,
}];
