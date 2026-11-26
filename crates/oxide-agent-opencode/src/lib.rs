//! OpenCode as a coding agent (ADR 0014, D-261): it speaks ACP itself as
//! `opencode acp`. Only an installed `opencode` is used (it's installed
//! by its own script or Homebrew, not run from npm here). Off until
//! turned on in Settings ▸ Tools ▸ AI Agents.

use std::path::PathBuf;

use oxide_acp::AgentCommand;
use oxide_workbench::agents::{self, AgentContribution};

pub fn agent() -> AgentContribution {
    let mut dirs = agents::program_dirs();
    // Its install script's folder.
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".opencode/bin"));
    }
    AgentContribution {
        id: "opencode",
        name: "OpenCode".into(),
        icon: oxide_render::Icon::from_svg(include_bytes!("../icons/agent.svg")),
        command: command(&dirs),
        default_enabled: false,
        limits: None,
        subagents: None,
    }
}

/// How to start it from what's in `dirs`.
pub fn command(dirs: &[PathBuf]) -> Result<AgentCommand, String> {
    let bin = agents::find_program_in(dirs, "opencode").ok_or("opencode isn't installed")?;
    Ok(agents::command_at(&bin, &["acp"]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_it_installed() {
        let dir = std::env::temp_dir().join(format!("oxide-opencode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(command(std::slice::from_ref(&dir)).is_err());
        std::fs::write(dir.join("opencode"), "").unwrap();
        assert_eq!(command(std::slice::from_ref(&dir)).unwrap().args, ["acp"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
