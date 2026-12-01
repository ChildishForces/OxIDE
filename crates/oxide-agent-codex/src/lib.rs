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
        mcp_client: Some(mcp_client()),
        skills: Some(skills),
    }
}

/// Codex as a client of the IDE's MCP server (D-693): an
/// `[mcp_servers.<name>]` table in `~/.codex/config.toml`, the rest of the
/// file (comments too) kept as it is.
pub fn mcp_client() -> agents::McpClient {
    agents::McpClient {
        name: "Codex",
        programs: &["codex"],
        config_path: |home| home.join(".codex/config.toml"),
        installed: |home| agents::find_program("codex").is_some() || home.join(".codex").is_dir(),
        edit: edit_config,
        has: |text, name| {
            toml::from_str::<toml::Table>(text)
                .is_ok_and(|t| t.get("mcp_servers").and_then(|s| s.get(name)).is_some())
        },
    }
}

/// `config.toml` with the server's table set, or removed: edited as
/// text, so the rest of the file (comments too) stays as it is.
fn edit_config(text: &str, entry: Option<&agents::McpEntry>) -> Result<String, String> {
    if !text.trim().is_empty() {
        toml::from_str::<toml::Table>(text)
            .map_err(|e| format!("its configuration isn't valid TOML: {e}"))?;
    }
    let name = entry.map_or(oxide_workbench::agent_pages::CLIENT_SERVER_NAME, |e| {
        &e.name
    });
    let headers = [
        format!("[mcp_servers.{name}]"),
        format!("[mcp_servers.\"{name}\"]"),
    ];
    // The table's lines (its header to the next header) taken out.
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = headers.iter().any(|h| t == h)
                || t.starts_with(&format!("[mcp_servers.{name}."))
                || t.starts_with(&format!("[mcp_servers.\"{name}\"."));
        }
        if !inside {
            out.push(line);
        }
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let mut s = out.join("\n");
    if let Some(e) = entry {
        let quote = |v: &str| toml::Value::String(v.to_string()).to_string();
        let args: Vec<String> = e.args.iter().map(|a| quote(a)).collect();
        if !s.is_empty() {
            s.push_str("\n\n");
        }
        s.push_str(&format!(
            "[mcp_servers.{name}]\ncommand = {}\nargs = [{}]",
            quote(&e.command),
            args.join(", ")
        ));
    }
    if !s.is_empty() {
        s.push('\n');
    }
    Ok(s)
}

/// Codex's skills (D-696): the project's `.codex/skills`, then the
/// user's `~/.codex/skills`.
pub fn skills(home: &std::path::Path, project: &std::path::Path) -> Vec<agents::Skill> {
    let mut all = agents::skills_in(&project.join(".codex/skills"));
    for s in agents::skills_in(&home.join(".codex/skills")) {
        if !all.iter().any(|x| x.name == s.name) {
            all.push(s);
        }
    }
    all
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

    #[test]
    fn its_config_gets_the_server_and_keeps_the_rest() {
        let before = "# mine\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"x\"\n";
        let e = agents::McpEntry {
            name: "oxide-ide".into(),
            command: "/a/oxide".into(),
            args: vec!["mcp".into()],
        };
        let after = edit_config(before, Some(&e)).unwrap();
        assert!(after.starts_with("# mine\nmodel = \"o3\""), "{after}");
        assert!(
            after.contains("[mcp_servers.oxide-ide]\ncommand = \"/a/oxide\"\nargs = [\"mcp\"]"),
            "{after}"
        );
        assert!((mcp_client().has)(&after, "oxide-ide"));
        assert!((mcp_client().has)(&after, "other"));
        let removed = edit_config(&after, None).unwrap();
        assert!(!(mcp_client().has)(&removed, "oxide-ide"));
        assert!(removed.contains("[mcp_servers.other]"));
        let fresh = edit_config("", Some(&e)).unwrap();
        assert!((mcp_client().has)(&fresh, "oxide-ide"), "{fresh}");
    }
}
