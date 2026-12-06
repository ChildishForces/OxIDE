// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "profile-ci",
        name: "ci-expression-completion",
        light: include_bytes!("images/ci-expression-completion.light.png"),
        dark: include_bytes!("images/ci-expression-completion.dark.png"),
        video: None,
    },
    Screenshot {
        page: "lang-yaml",
        name: "yaml-completion",
        light: include_bytes!("images/yaml-completion.light.png"),
        dark: include_bytes!("images/yaml-completion.dark.png"),
        video: None,
    },
];
