//! Claude Code as a coding agent (ADR 0014): run through its ACP adapter,
//! `@agentclientprotocol/claude-agent-acp`, which drives Claude Code with
//! the user's own sign-in. An installed `claude-agent-acp` is used if
//! there is one, else `npx` fetches and runs the adapter.
//!
//! An app opened from the Finder doesn't get the shell's `PATH`, so the
//! programs are also looked for where Node is usually installed (nvm,
//! Homebrew; `oxide_workbench::agents::program_dirs`), and the adapter
//! gets the folder found on its `PATH`.

use std::path::PathBuf;

use oxide_acp::AgentCommand;
use oxide_workbench::agents::{self, AgentContribution};

/// The adapter's npm package.
pub const ADAPTER: &str = "@agentclientprotocol/claude-agent-acp";

/// Claude Code, if it can start (else why not). On unless turned off.
pub fn agent() -> AgentContribution {
    AgentContribution {
        id: "claude",
        name: "Claude Code".into(),
        icon: oxide_render::Icon::from_svg(include_bytes!("../icons/agent.svg")),
        command: command(&agents::program_dirs()),
        default_enabled: true,
    }
}

/// How to start the adapter from what's in `dirs`.
pub fn command(dirs: &[PathBuf]) -> Result<AgentCommand, String> {
    agents::installed_or_npx(dirs, "claude-agent-acp", &[], ADAPTER, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installed adapter first, else `npx` running it, else why not;
    /// the folder found goes on its `PATH`.
    #[test]
    fn finds_the_adapter_or_npx() {
        let dir = std::env::temp_dir().join(format!("oxide-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(command(std::slice::from_ref(&dir)).is_err());
        std::fs::write(dir.join("npx"), "").unwrap();
        let c = command(std::slice::from_ref(&dir)).unwrap();
        assert!(c.program.ends_with("npx"));
        assert_eq!(c.args, ["-y", ADAPTER]);
        assert!(c.env[0].1.starts_with(&dir.display().to_string()));
        std::fs::write(dir.join("claude-agent-acp"), "").unwrap();
        let c = command(std::slice::from_ref(&dir)).unwrap();
        assert!(c.program.ends_with("claude-agent-acp") && c.args.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
