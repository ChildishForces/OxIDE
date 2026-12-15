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
        command: command(&agents::program_dirs(), None),
        resolve: Some(|root| command(&agents::program_dirs(), Some(root))),
        default_enabled: false,
        limits: None,
        subagents: None,
        turn_end: None,
        tasks: None,
        mcp_client: Some(mcp_client()),
        skills: Some(skills),
        api_key_env: Some("OPENAI_API_KEY"),
        terminal: Some(agents::TerminalCommand {
            program: "codex",
            resume: &["resume", "--last"],
        }),
        phone_modes: &["read-only"],
        phone_modes_ask_less: &[],
    }
}

/// Codex as a client of the IDE's MCP server (D-693): an
/// `[mcp_servers.<name>]` table in `~/.codex/config.toml`, the rest of the
/// file (comments too) kept as it is.
pub fn mcp_client() -> agents::McpClient {
    agents::McpClient {
        id: "codex",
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

/// `config.toml` with the server's table set, or removed (D-709): edited
/// with a TOML editor, so the rest of the file (comments, layout, the
/// server written as a table, an inline table or dotted keys) stays as it
/// is, and the result is parsed again before it's given back.
fn edit_config(text: &str, entry: Option<&agents::McpEntry>) -> Result<String, String> {
    use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value, value};
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("its configuration isn't valid TOML: {e}"))?;
    let name = entry.map_or(oxide_workbench::agent_pages::CLIENT_SERVER_NAME, |e| {
        &e.name
    });
    match entry {
        Some(e) => {
            let args: Array = e.args.iter().map(String::as_str).collect();
            if !doc.contains_key("mcp_servers") {
                let mut t = Table::new();
                t.set_implicit(true);
                doc.insert("mcp_servers", Item::Table(t));
            }
            match &mut doc["mcp_servers"] {
                Item::Table(servers) => {
                    servers.remove(name);
                    let mut t = Table::new();
                    t.insert("command", value(e.command.as_str()));
                    t.insert("args", value(args));
                    servers.insert(name, Item::Table(t));
                }
                Item::Value(Value::InlineTable(servers)) => {
                    servers.remove(name);
                    let mut t = InlineTable::new();
                    t.insert("command", e.command.as_str().into());
                    t.insert("args", Value::Array(args));
                    servers.insert(name, Value::InlineTable(t));
                }
                _ => return Err("its configuration's mcp_servers isn't a table".into()),
            }
        }
        None => {
            if let Some(servers) = doc.get_mut("mcp_servers").and_then(Item::as_table_like_mut) {
                servers.remove(name);
            }
        }
    }
    let out = doc.to_string();
    toml::from_str::<toml::Table>(&out)
        .map_err(|e| format!("the edited configuration wouldn't be valid TOML: {e}"))?;
    Ok(out)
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

/// How to start it from what's in `dirs`: in `root`'s project, fetched
/// with its package manager (D-1089).
pub fn command(dirs: &[PathBuf], root: Option<&std::path::Path>) -> Result<AgentCommand, String> {
    agents::installed_or_fetched(
        dirs,
        "codex-acp",
        &[],
        root,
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
        assert!(command(std::slice::from_ref(&dir), None).is_err());
        std::fs::write(dir.join("npx"), "").unwrap();
        assert_eq!(
            command(std::slice::from_ref(&dir), None).unwrap().args,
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

    /// Its forms other than a plain table (D-709): a header with a
    /// comment after it, dotted keys, an inline table; each edited in
    /// place, never a second table, and the file still valid.
    #[test]
    fn its_config_is_edited_in_any_form() {
        let e = agents::McpEntry {
            name: "oxide-ide".into(),
            command: "/b/oxide".into(),
            args: vec!["mcp".into()],
        };
        let count = |t: &str| t.matches("oxide-ide").count();
        for before in [
            "[mcp_servers.oxide-ide] # ours\ncommand = \"/a/oxide\"\nargs = [\"mcp\"]\n",
            "mcp_servers.oxide-ide.command = \"/a/oxide\"\nmcp_servers.oxide-ide.args = [\"mcp\"]\n",
            "mcp_servers = { oxide-ide = { command = \"/a/oxide\", args = [\"mcp\"] }, other = { command = \"x\" } }\n",
            "[mcp_servers]\n\"oxide-ide\" = { command = \"/a/oxide\" }\n",
        ] {
            let after = edit_config(before, Some(&e)).unwrap();
            toml::from_str::<toml::Table>(&after).unwrap_or_else(|x| panic!("{after}: {x}"));
            assert_eq!(count(&after), 1, "{after}");
            assert!(
                after.contains("/b/oxide") && !after.contains("/a/oxide"),
                "{after}"
            );
            let removed = edit_config(&after, None).unwrap();
            assert!(!(mcp_client().has)(&removed, "oxide-ide"), "{removed}");
        }
        let kept = edit_config(
            "# top\n[mcp_servers.other] # theirs\ncommand = \"x\"\n",
            Some(&e),
        )
        .unwrap();
        assert!(
            kept.contains("# top") && kept.contains("# theirs"),
            "{kept}"
        );
        assert!(edit_config("mcp_servers = 3\n", Some(&e)).is_err());
        assert!(edit_config("[x\n", Some(&e)).is_err());
    }
}
