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
        command: command(&agents::program_dirs(), None),
        resolve: Some(|root| command(&agents::program_dirs(), Some(root))),
        default_enabled: false,
        limits: None,
        subagents: None,
        turn_end: None,
        tasks: None,
        mcp_client: Some(mcp_client()),
        skills: Some(skills),
        api_key_env: Some("GEMINI_API_KEY"),
        terminal: Some(agents::TerminalCommand {
            program: "gemini",
            resume: &[],
        }),
        phone_modes: &["default"],
        phone_modes_ask_less: &[],
    }
}

/// Gemini CLI as a client of the IDE's MCP server (D-693): `mcpServers`
/// in its user settings, `~/.gemini/settings.json`.
pub fn mcp_client() -> agents::McpClient {
    agents::McpClient {
        id: "gemini-cli",
        name: "Gemini CLI",
        programs: &["gemini"],
        config_path: |home| home.join(".gemini/settings.json"),
        installed: |home| agents::find_program("gemini").is_some() || home.join(".gemini").is_dir(),
        edit: |text, entry| {
            let value = entry.map(|e| serde_json::json!({ "command": e.command, "args": e.args }));
            let name = entry.map_or(oxide_workbench::agent_pages::CLIENT_SERVER_NAME, |e| {
                &e.name
            });
            oxide_workbench::agent_pages::json_set(text, &["mcpServers"], name, value)
        },
        has: |text, name| oxide_workbench::agent_pages::json_has(text, &["mcpServers"], name),
    }
}

/// Gemini CLI's skills (D-696): the project's `.gemini/skills`, then
/// the user's.
pub fn skills(home: &std::path::Path, project: &std::path::Path) -> Vec<agents::Skill> {
    let mut all = agents::skills_in(&project.join(".gemini/skills"));
    for s in agents::skills_in(&home.join(".gemini/skills")) {
        if !all.iter().any(|x| x.name == s.name) {
            all.push(s);
        }
    }
    all
}

/// How to start it from what's in `dirs`: in `root`'s project, fetched
/// with its package manager (D-1089).
pub fn command(dirs: &[PathBuf], root: Option<&std::path::Path>) -> Result<AgentCommand, String> {
    agents::installed_or_fetched(
        dirs,
        "gemini",
        &["--acp"],
        root,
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
        let c = command(std::slice::from_ref(&dir), None).unwrap();
        assert_eq!(c.args, ["-y", PACKAGE, "--acp"]);
        std::fs::write(dir.join("gemini"), "").unwrap();
        let c = command(std::slice::from_ref(&dir), None).unwrap();
        assert!(c.program.ends_with("gemini") && c.args == ["--acp"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
