// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[Screenshot {
    page: "profile-dotnet",
    name: "dotnet-window",
    light: include_bytes!("images/dotnet-window.light.png"),
    dark: include_bytes!("images/dotnet-window.dark.png"),
    video: None,
}];
