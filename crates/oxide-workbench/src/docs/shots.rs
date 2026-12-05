// This crate's documentation screenshots (D-1045). Written by
// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't
// edit by hand.

use super::screenshot::Screenshot;

pub const SCREENSHOTS: &[Screenshot] = &[
    Screenshot {
        page: "coding-agents",
        name: "agent-sessions",
        light: include_bytes!("images/agent-sessions.light.png"),
        dark: include_bytes!("images/agent-sessions.dark.png"),
    },
    Screenshot {
        page: "git",
        name: "blame",
        light: include_bytes!("images/blame.light.png"),
        dark: include_bytes!("images/blame.dark.png"),
    },
    Screenshot {
        page: "git",
        name: "branches-popup",
        light: include_bytes!("images/branches-popup.light.png"),
        dark: include_bytes!("images/branches-popup.dark.png"),
    },
    Screenshot {
        page: "debugger",
        name: "breakpoint",
        light: include_bytes!("images/breakpoint.light.png"),
        dark: include_bytes!("images/breakpoint.dark.png"),
    },
    Screenshot {
        page: "git",
        name: "commit-window",
        light: include_bytes!("images/commit-window.light.png"),
        dark: include_bytes!("images/commit-window.dark.png"),
    },
    Screenshot {
        page: "completion",
        name: "completion",
        light: include_bytes!("images/completion.light.png"),
        dark: include_bytes!("images/completion.dark.png"),
    },
    Screenshot {
        page: "code-actions",
        name: "context-actions",
        light: include_bytes!("images/context-actions.light.png"),
        dark: include_bytes!("images/context-actions.dark.png"),
    },
    Screenshot {
        page: "run-configurations",
        name: "edit-configurations",
        light: include_bytes!("images/edit-configurations.light.png"),
        dark: include_bytes!("images/edit-configurations.dark.png"),
    },
    Screenshot {
        page: "navigation",
        name: "file-structure",
        light: include_bytes!("images/file-structure.light.png"),
        dark: include_bytes!("images/file-structure.dark.png"),
    },
    Screenshot {
        page: "getting-started",
        name: "find-action",
        light: include_bytes!("images/find-action.light.png"),
        dark: include_bytes!("images/find-action.dark.png"),
    },
    Screenshot {
        page: "find-replace",
        name: "find-bar",
        light: include_bytes!("images/find-bar.light.png"),
        dark: include_bytes!("images/find-bar.dark.png"),
    },
    Screenshot {
        page: "find-replace",
        name: "find-in-files",
        light: include_bytes!("images/find-in-files.light.png"),
        dark: include_bytes!("images/find-in-files.dark.png"),
    },
    Screenshot {
        page: "navigation",
        name: "find-usages",
        light: include_bytes!("images/find-usages.light.png"),
        dark: include_bytes!("images/find-usages.dark.png"),
    },
    Screenshot {
        page: "git",
        name: "git-log",
        light: include_bytes!("images/git-log.light.png"),
        dark: include_bytes!("images/git-log.dark.png"),
    },
    Screenshot {
        page: "getting-started",
        name: "main-window",
        light: include_bytes!("images/main-window.light.png"),
        dark: include_bytes!("images/main-window.dark.png"),
    },
    Screenshot {
        page: "completion",
        name: "parameter-info",
        light: include_bytes!("images/parameter-info.light.png"),
        dark: include_bytes!("images/parameter-info.dark.png"),
    },
    Screenshot {
        page: "problems",
        name: "problems-window",
        light: include_bytes!("images/problems-window.light.png"),
        dark: include_bytes!("images/problems-window.dark.png"),
    },
    Screenshot {
        page: "project-view",
        name: "project-view",
        light: include_bytes!("images/project-view.light.png"),
        dark: include_bytes!("images/project-view.dark.png"),
    },
    Screenshot {
        page: "completion",
        name: "quick-documentation",
        light: include_bytes!("images/quick-documentation.light.png"),
        dark: include_bytes!("images/quick-documentation.dark.png"),
    },
    Screenshot {
        page: "search-everywhere",
        name: "recent-files",
        light: include_bytes!("images/recent-files.light.png"),
        dark: include_bytes!("images/recent-files.dark.png"),
    },
    Screenshot {
        page: "run-configurations",
        name: "run-anything",
        light: include_bytes!("images/run-anything.light.png"),
        dark: include_bytes!("images/run-anything.dark.png"),
    },
    Screenshot {
        page: "project-security",
        name: "safe-mode-prompt",
        light: include_bytes!("images/safe-mode-prompt.light.png"),
        dark: include_bytes!("images/safe-mode-prompt.dark.png"),
    },
    Screenshot {
        page: "search-everywhere",
        name: "search-everywhere",
        light: include_bytes!("images/search-everywhere.light.png"),
        dark: include_bytes!("images/search-everywhere.dark.png"),
    },
    Screenshot {
        page: "settings",
        name: "settings",
        light: include_bytes!("images/settings.light.png"),
        dark: include_bytes!("images/settings.dark.png"),
    },
    Screenshot {
        page: "settings",
        name: "settings-search",
        light: include_bytes!("images/settings-search.light.png"),
        dark: include_bytes!("images/settings-search.dark.png"),
    },
    Screenshot {
        page: "git",
        name: "show-diff",
        light: include_bytes!("images/show-diff.light.png"),
        dark: include_bytes!("images/show-diff.dark.png"),
    },
    Screenshot {
        page: "navigation",
        name: "structure-window",
        light: include_bytes!("images/structure-window.light.png"),
        dark: include_bytes!("images/structure-window.dark.png"),
    },
    Screenshot {
        page: "git",
        name: "vcs-operations",
        light: include_bytes!("images/vcs-operations.light.png"),
        dark: include_bytes!("images/vcs-operations.dark.png"),
    },
    Screenshot {
        page: "getting-started",
        name: "welcome-screen",
        light: include_bytes!("images/welcome-screen.light.png"),
        dark: include_bytes!("images/welcome-screen.dark.png"),
    },
];
