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
use oxide_workbench::agents::{self, AgentContribution, Limit};
use serde_json::Value;

/// The adapter's npm package.
pub const ADAPTER: &str = "@agentclientprotocol/claude-agent-acp";

/// Its page in the documentation (D-431): Claude Code in OxIDE's chat, and
/// in a terminal reading OxIDE's docs through `oxide mcp`.
pub fn docs() -> Vec<oxide_workbench::docs::DocPage> {
    vec![oxide_workbench::docs::page(
        "agent-claude",
        include_str!("../docs/agent-claude.md"),
    )]
}

/// Claude Code, if it can start (else why not). On unless turned off.
pub fn agent() -> AgentContribution {
    AgentContribution {
        id: "claude",
        name: "Claude Code".into(),
        icon: oxide_render::Icon::from_svg(include_bytes!("../icons/agent.svg")),
        command: command(&agents::program_dirs(), None),
        resolve: Some(|root| command(&agents::program_dirs(), Some(root))),
        default_enabled: true,
        limits: Some(limits),
        subagents: Some(subagents),
        mcp_client: Some(mcp_client()),
        skills: Some(skills),
        api_key_env: Some("ANTHROPIC_API_KEY"),
        terminal: Some(agents::TerminalCommand {
            program: "claude",
            resume: &["--continue"],
        }),
    }
}

/// Claude Code as a client of the IDE's MCP server (D-693): its user
/// scope, `mcpServers` in `~/.claude.json`, which every project's
/// sessions see; the server as a stdio one.
pub fn mcp_client() -> agents::McpClient {
    agents::McpClient {
        id: "claude-code",
        name: "Claude Code",
        programs: &["claude"],
        config_path: |home| home.join(".claude.json"),
        installed: |home| agents::find_program("claude").is_some() || home.join(".claude").is_dir(),
        edit: |text, entry| {
            let value = entry.map(|e| {
                serde_json::json!({ "type": "stdio", "command": e.command, "args": e.args, "env": {} })
            });
            let name = entry.map_or(oxide_workbench::agent_pages::CLIENT_SERVER_NAME, |e| {
                &e.name
            });
            oxide_workbench::agent_pages::json_set(text, &["mcpServers"], name, value)
        },
        has: |text, name| oxide_workbench::agent_pages::json_has(text, &["mcpServers"], name),
    }
}

/// Claude Code's skills (D-696): the user's (`~/.claude/skills`), then
/// the project's (`.claude/skills`); of two with one name, the user's
/// (Claude Code's own order: personal skills over the project's; D-709).
pub fn skills(home: &std::path::Path, project: &std::path::Path) -> Vec<agents::Skill> {
    let mut all = agents::skills_in(&home.join(".claude/skills"));
    for s in agents::skills_in(&project.join(".claude/skills")) {
        if !all.iter().any(|x| x.name == s.name) {
            all.push(s);
        }
    }
    all
}

/// Subagents (D-368): the adapter stamps each update a subagent makes
/// with the id of the Agent (or, before, Task) tool call that launched it,
/// in `_meta.claudeCode.parentToolUseId`, and names the tool of each call
/// in `_meta.claudeCode.toolName`.
pub fn subagents(meta: &Value) -> agents::Subagent {
    let claude = &meta["claudeCode"];
    agents::Subagent {
        parent: claude["parentToolUseId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        launches: matches!(claude["toolName"].as_str(), Some("Agent" | "Task")),
    }
}

/// The account's limits (D-264): the adapter passes on each of Claude
/// Code's `rate_limit_event`s in a `usage_update`'s
/// `_meta["_claude/rateLimit"]`: `unifiedWindows` (each window's
/// `utilization`, 0 to 1, and `resetsAt`, seconds since the epoch) or, from
/// older versions, one window (`rateLimitType`, `utilization`, `resetsAt`).
/// The 5-hour window first, then the weekly ones.
pub fn limits(meta: &Value) -> Option<Vec<Limit>> {
    let info = meta.get("_claude/rateLimit")?;
    let mut windows: Vec<(String, &Value)> = match info["unifiedWindows"].as_object() {
        Some(w) => w.iter().map(|(k, v)| (k.clone(), v)).collect(),
        None => vec![(info["rateLimitType"].as_str()?.to_string(), info)],
    };
    let rank = |k: &str| match k {
        "five_hour" => 0,
        "seven_day" => 1,
        _ => 2,
    };
    windows.sort_by_key(|(k, _)| rank(k));
    let out: Vec<Limit> = windows
        .into_iter()
        .filter_map(|(k, w)| {
            let used = w["utilization"].as_f64()?;
            let (short, name) = match k.as_str() {
                "five_hour" => ("5h".to_string(), "5-hour limit".to_string()),
                "seven_day" => ("7d".into(), "Weekly limit".into()),
                "seven_day_opus" => ("7d Opus".into(), "Weekly Opus limit".into()),
                "seven_day_sonnet" => ("7d Sonnet".into(), "Weekly Sonnet limit".into()),
                other => (other.replace('_', " "), other.replace('_', " ")),
            };
            Some(Limit {
                short,
                name,
                used: (used * 100.0).clamp(0.0, 100.0) as f32,
                resets: w["resetsAt"].as_f64().map(|s| s as u64),
            })
        })
        .collect();
    (!out.is_empty()).then_some(out)
}

/// How to start the adapter from what's in `dirs`: in `root`'s project,
/// fetched with its package manager (D-1089).
pub fn command(dirs: &[PathBuf], root: Option<&std::path::Path>) -> Result<AgentCommand, String> {
    agents::installed_or_fetched(
        dirs,
        "claude-agent-acp",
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

    /// Limits from the adapter's `_meta` (both shapes), the 5-hour first.
    #[test]
    fn reads_the_accounts_limits() {
        let meta: Value = serde_json::from_str(
            r#"{"_claude/rateLimit":{"status":"allowed","resetsAt":1795496400,
            "rateLimitType":"five_hour","unifiedWindows":{
              "seven_day":{"utilization":0.12,"resetsAt":1796083200},
              "five_hour":{"utilization":0.46,"resetsAt":1795496400}}}}"#,
        )
        .unwrap();
        let l = limits(&meta).unwrap();
        assert_eq!(l[0].short, "5h");
        assert!((l[0].used - 46.0).abs() < 0.01);
        assert_eq!(l[0].resets, Some(1_795_496_400));
        assert_eq!(l[1].name, "Weekly limit");
        let old: Value = serde_json::from_str(
            r#"{"_claude/rateLimit":{"rateLimitType":"seven_day","utilization":0.5}}"#,
        )
        .unwrap();
        assert_eq!(limits(&old).unwrap()[0].short, "7d");
        assert_eq!(limits(&serde_json::json!({"_claude/model":"x"})), None);
    }

    /// An installed adapter first, else `npx` running it, else why not;
    /// the folder found goes on its `PATH`.
    #[test]
    fn finds_the_adapter_or_npx() {
        let dir = std::env::temp_dir().join(format!("oxide-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(command(std::slice::from_ref(&dir), None).is_err());
        std::fs::write(dir.join("npx"), "").unwrap();
        let c = command(std::slice::from_ref(&dir), None).unwrap();
        assert!(c.program.ends_with("npx"));
        assert_eq!(c.args, ["-y", ADAPTER]);
        assert!(c.env[0].1.starts_with(&dir.display().to_string()));
        std::fs::write(dir.join("claude-agent-acp"), "").unwrap();
        let c = command(std::slice::from_ref(&dir), None).unwrap();
        assert!(c.program.ends_with("claude-agent-acp") && c.args.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
