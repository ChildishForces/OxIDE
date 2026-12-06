// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "profile-go",
        name: "go-completion",
        light: include_bytes!("images/go-completion.light.png"),
        dark: include_bytes!("images/go-completion.dark.png"),
        video: None,
    },
    Screenshot {
        page: "profile-go",
        name: "go-modules-window",
        light: include_bytes!("images/go-modules-window.light.png"),
        dark: include_bytes!("images/go-modules-window.dark.png"),
        video: None,
    },
];
