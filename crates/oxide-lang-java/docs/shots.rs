// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "profile-gradle",
        name: "java-completion",
        light: include_bytes!("images/java-completion.light.png"),
        dark: include_bytes!("images/java-completion.dark.png"),
        video: None,
    },
    Screenshot {
        page: "profile-maven",
        name: "maven-window",
        light: include_bytes!("images/maven-window.light.png"),
        dark: include_bytes!("images/maven-window.dark.png"),
        video: None,
    },
];
