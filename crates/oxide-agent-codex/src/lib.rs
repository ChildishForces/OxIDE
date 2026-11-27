//! OpenAI's Codex CLI as a coding agent (ADR 0014, D-261): through Zed's
//! ACP adapter, `@zed-industries/codex-acp` (an installed `codex-acp`
//! first, else `npx`). It signs in with Codex's own login or an API key.
//! Off until turned on in Settings ▸ Tools ▸ AI Agents.

use std::path::PathBuf;

use oxide_acp::AgentCommand;
use oxide_workbench::agents::{self, AgentContribution};

/// The adapter's npm package.
pub const ADAPTER: &str = "@zed-industries/codex-acp";

pub fn agent() -> AgentContribution {
    AgentContribution {
        id: "codex",
        name: "Codex".into(),
        icon: oxide_render::Icon::from_svg(include_bytes!("../icons/agent.svg")),
        command: command(&agents::program_dirs()),
        default_enabled: false,
        limits: None,
        subagents: None,
    }
}

/// How to start it from what's in `dirs`.
pub fn command(dirs: &[PathBuf]) -> Result<AgentCommand, String> {
    agents::installed_or_fetched(
        dirs,
        "codex-acp",
        &[],
        None,
        &agents::Fetch {
            package: ADAPTER,
            bin: None,
            args: &[],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_the_adapter_with_npx() {
        let dir = std::env::temp_dir().join(format!("oxide-codex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(command(std::slice::from_ref(&dir)).is_err());
        std::fs::write(dir.join("npx"), "").unwrap();
        assert_eq!(
            command(std::slice::from_ref(&dir)).unwrap().args,
            ["-y", ADAPTER]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
