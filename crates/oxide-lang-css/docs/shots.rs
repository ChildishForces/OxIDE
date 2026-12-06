// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "lang-css",
        name: "css-completion",
        light: include_bytes!("images/css-completion.light.png"),
        dark: include_bytes!("images/css-completion.dark.png"),
        video: None,
    },
    Screenshot {
        page: "lang-css",
        name: "css-introduce-variable",
        light: include_bytes!("images/css-introduce-variable.light.png"),
        dark: include_bytes!("images/css-introduce-variable.dark.png"),
        video: None,
    },
];
