// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "markdown",
        name: "markdown-preview",
        light: include_bytes!("images/markdown-preview.light.png"),
        dark: include_bytes!("images/markdown-preview.dark.png"),
        video: None,
    },
    Screenshot {
        page: "markdown",
        name: "markdown-table",
        light: include_bytes!("images/markdown-table.light.png"),
        dark: include_bytes!("images/markdown-table.dark.png"),
        video: None,
    },
];
