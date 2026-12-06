// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use oxide_workbench::docs::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "profile-anchor",
        name: "anchor-toml-completion",
        light: include_bytes!("images/anchor-toml-completion.light.png"),
        dark: include_bytes!("images/anchor-toml-completion.dark.png"),
        video: None,
    },
    Screenshot {
        page: "profile-rust",
        name: "cargo-window",
        light: include_bytes!("images/cargo-window.light.png"),
        dark: include_bytes!("images/cargo-window.dark.png"),
        video: None,
    },
    Screenshot {
        page: "profile-anchor",
        name: "solana-window",
        light: include_bytes!("images/solana-window.light.png"),
        dark: include_bytes!("images/solana-window.dark.png"),
        video: None,
    },
];
