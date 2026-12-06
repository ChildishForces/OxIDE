// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "lang-json",
        name: "json-completion",
        light: include_bytes!("images/json-completion.light.png"),
        dark: include_bytes!("images/json-completion.dark.png"),
        video: None,
    },
    Screenshot {
        page: "lang-json",
        name: "json-schema-widget",
        light: include_bytes!("images/json-schema-widget.light.png"),
        dark: include_bytes!("images/json-schema-widget.dark.png"),
        video: None,
    },
];
