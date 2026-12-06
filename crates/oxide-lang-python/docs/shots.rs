// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[Screenshot {
    page: "profile-python",
    name: "python-completion",
    light: include_bytes!("images/python-completion.light.png"),
    dark: include_bytes!("images/python-completion.dark.png"),
    video: None,
}];
