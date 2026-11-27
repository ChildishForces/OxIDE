//! Google's Gemini CLI as a coding agent (ADR 0014, D-261): it speaks ACP
//! itself when started with `--acp` (an installed `gemini` first, else
//! `npx -y @google/gemini-cli`). It signs in with its own login.
//! Off until turned on in Settings ▸ Tools ▸ AI Agents.

use std::path::PathBuf;

use oxide_acp::AgentCommand;
use oxide_workbench::agents::{self, AgentContribution};

/// Its npm package.
pub const PACKAGE: &str = "@google/gemini-cli";

pub fn agent() -> AgentContribution {
    AgentContribution {
        id: "gemini",
        name: "Gemini CLI".into(),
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
        "gemini",
        &["--acp"],
        None,
        &agents::Fetch {
            package: PACKAGE,
            bin: None,
            args: &["--acp"],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_it_in_acp_mode() {
        let dir = std::env::temp_dir().join(format!("oxide-gemini-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("npx"), "").unwrap();
        let c = command(std::slice::from_ref(&dir)).unwrap();
        assert_eq!(c.args, ["-y", PACKAGE, "--acp"]);
        std::fs::write(dir.join("gemini"), "").unwrap();
        let c = command(std::slice::from_ref(&dir)).unwrap();
        assert!(c.program.ends_with("gemini") && c.args == ["--acp"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
