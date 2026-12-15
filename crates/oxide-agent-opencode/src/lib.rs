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
        resolve: None,
        default_enabled: false,
        limits: None,
        subagents: None,
        turn_end: None,
        tasks: None,
        mcp_client: Some(mcp_client()),
        skills: Some(skills),
        api_key_env: None,
        terminal: Some(agents::TerminalCommand {
            program: "opencode",
            resume: &["--continue"],
        }),
        phone_modes: &["plan"],
        phone_modes_ask_less: &[],
    }
}

/// OpenCode as a client of the IDE's MCP server (D-693): `mcp` in its
/// global configuration, `~/.config/opencode/opencode.json`, as a local
/// (stdio) server.
pub fn mcp_client() -> agents::McpClient {
    agents::McpClient {
        id: "opencode",
        name: "OpenCode",
        programs: &["opencode"],
        config_path: |home| home.join(".config/opencode/opencode.json"),
        installed: |home| {
            agents::find_program("opencode").is_some() || home.join(".config/opencode").is_dir()
        },
        edit: |text, entry| {
            let value = entry.map(|e| {
                let mut command = vec![e.command.clone()];
                command.extend(e.args.iter().cloned());
                serde_json::json!({ "type": "local", "command": command, "enabled": true })
            });
            let name = entry.map_or(oxide_workbench::agent_pages::CLIENT_SERVER_NAME, |e| {
                &e.name
            });
            oxide_workbench::agent_pages::json_set(text, &["mcp"], name, value)
        },
        has: |text, name| oxide_workbench::agent_pages::json_has(text, &["mcp"], name),
    }
}

/// OpenCode's skills (D-696): the project's `.opencode/skill`, then the
/// user's `~/.config/opencode/skill`.
pub fn skills(home: &std::path::Path, project: &std::path::Path) -> Vec<agents::Skill> {
    let mut all = agents::skills_in(&project.join(".opencode/skill"));
    for s in agents::skills_in(&home.join(".config/opencode/skill")) {
        if !all.iter().any(|x| x.name == s.name) {
            all.push(s);
        }
    }
    all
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
