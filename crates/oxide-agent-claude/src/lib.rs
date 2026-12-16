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
        turn_end: Some(turn_end),
        tasks: Some(tasks),
        mcp_client: Some(mcp_client()),
        skills: Some(skills),
        api_key_env: Some("ANTHROPIC_API_KEY"),
        terminal: Some(agents::TerminalCommand {
            program: "claude",
            resume: &["--continue"],
        }),
        phone_modes: &["default", "plan"],
        phone_modes_ask_less: &["acceptEdits", "auto"],
    }
}

/// Whether an update ends Claude Code's turn (D-1114), for turns it
/// begins on its own, which no prompt's response ends. Each turn ends with
/// a `usage_update` carrying the turn's cost (its SDK result), and the
/// result's origin when there is one (`_claude/origin`; traced through
/// `claude-agent-acp` 0.115.1: `task-notification` for a monitor's or a
/// background command's report; a scheduled wakeup has none).
pub fn turn_end(u: &oxide_acp::SessionUpdate) -> Option<Option<&'static str>> {
    let oxide_acp::SessionUpdate::Usage {
        cost: Some(_),
        meta,
        ..
    } = u
    else {
        return None;
    };
    // Only the origin traced is named; others (`peer`, `coordinator`,
    // `observer`) say just that it resumed.
    Some(
        (meta["_claude/origin"]["kind"].as_str() == Some("task-notification"))
            .then_some("a background task reported back"),
    )
}

/// Claude Code's monitors (traced through `claude-agent-acp` 0.117.1): a
/// `Monitor` tool call starts one, its result's `_meta.claudeCode.
/// toolResponse` giving the task's `taskId`, `timeoutMs` and `persistent`
/// (no timeout), its input the `description` and `command` (or a
/// WebSocket's `ws.url`); `TaskStop`
/// stops a task by `task_id` (its input, or its result's). A monitor whose
/// command ends on its own isn't reported to a client that isn't AIR's: it
/// is listed until it times out.
pub fn tasks(meta: &Value, input: Option<&Value>) -> Option<agents::TaskEvent> {
    let claude = &meta["claudeCode"];
    let response = &claude["toolResponse"];
    match claude["toolName"].as_str()? {
        "Monitor" => {
            let id = response["taskId"].as_str()?.to_string();
            let input = input.unwrap_or(&Value::Null);
            let text = |k: &str| input[k].as_str().unwrap_or_default().to_string();
            Some(agents::TaskEvent::Monitor {
                id,
                description: text("description"),
                // A WebSocket source has its address instead.
                command: input["command"]
                    .as_str()
                    .or_else(|| input["ws"]["url"].as_str())
                    .unwrap_or_default()
                    .to_string(),
                timeout_ms: (response["persistent"] != true)
                    .then(|| response["timeoutMs"].as_u64())
                    .flatten(),
            })
        }
        "TaskStop" => {
            let id = response["task_id"]
                .as_str()
                .or_else(|| input.and_then(|i| i["task_id"].as_str()))?;
            // Only once it says it stopped (its result), not as it's asked.
            response
                .is_object()
                .then(|| agents::TaskEvent::Stopped(id.into()))
        }
        _ => None,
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
///
/// A background subagent (D-1091): its launch says `run_in_background` in
/// its input, or its result says `isAsync` (`_meta.claudeCode.toolResponse`,
/// "Async agent launched successfully"). A subagent ends by calling
/// `SubagentHandback` with its report in `message`.
pub fn subagents(meta: &Value, input: Option<&Value>) -> agents::Subagent {
    let claude = &meta["claudeCode"];
    let tool = claude["toolName"].as_str();
    let launches = matches!(tool, Some("Agent" | "Task"));
    let hands_back = tool == Some("SubagentHandback");
    agents::Subagent {
        parent: claude["parentToolUseId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        launches,
        background: launches
            && (input.is_some_and(|i| i["run_in_background"] == true)
                || claude["toolResponse"]["isAsync"] == true
                || claude["toolResponse"]["status"] == "async_launched"),
        hands_back,
        report: input
            .filter(|_| hands_back)
            .and_then(|i| i["message"].as_str())
            .map(str::to_string),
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
    /// A turn's end (D-1114), as traced: the `usage_update` with the
    /// turn's cost; a monitor's or background command's report names its
    /// origin; other usage updates end nothing.
    #[test]
    fn a_turn_ends_with_its_cost() {
        let usage = |cost: bool, meta: Value| oxide_acp::SessionUpdate::Usage {
            used: 31159,
            size: 1_000_000,
            cost: cost.then(|| (0.145407, "USD".to_string())),
            meta,
        };
        let model = serde_json::json!({ "_claude/model": "claude-opus-5-5" });
        assert_eq!(turn_end(&usage(false, model.clone())), None);
        assert_eq!(
            turn_end(&usage(
                true,
                serde_json::json!({
                    "_claude/origin": { "kind": "task-notification", "producer": "session-task" },
                    "_claude/model": "claude-opus-5-5",
                })
            )),
            Some(Some("a background task reported back"))
        );
        assert_eq!(
            turn_end(&usage(
                true,
                serde_json::json!({ "_claude/origin": { "kind": "human" } })
            )),
            Some(None)
        );
        assert_eq!(turn_end(&usage(true, model)), Some(None));
        assert_eq!(
            turn_end(&oxide_acp::SessionUpdate::AgentChunk("FIRED".into())),
            None
        );
    }

    use super::*;

    /// Monitors as the adapter reports them (0.117.1, traced): started by
    /// a `Monitor` call's result, with its input; stopped by `TaskStop`'s
    /// result; a persistent one has no timeout; the calls' other updates
    /// say nothing.
    #[test]
    fn monitors_start_and_stop() {
        let input = serde_json::json!({
            "command": "for i in 1 2 3; do sleep 4; echo tick $i; done",
            "description": "ticks",
            "timeout_ms": 300000,
        });
        let started = serde_json::json!({ "claudeCode": {
            "toolResponse": { "taskId": "bq3vb651q", "timeoutMs": 300000, "persistent": false },
            "toolName": "Monitor",
        }});
        assert_eq!(
            tasks(&started, Some(&input)),
            Some(agents::TaskEvent::Monitor {
                id: "bq3vb651q".into(),
                description: "ticks".into(),
                command: "for i in 1 2 3; do sleep 4; echo tick $i; done".into(),
                timeout_ms: Some(300_000),
            })
        );
        let persistent = serde_json::json!({ "claudeCode": {
            "toolResponse": { "taskId": "b1", "timeoutMs": 300000, "persistent": true },
            "toolName": "Monitor",
        }});
        assert!(matches!(
            tasks(&persistent, None),
            Some(agents::TaskEvent::Monitor {
                timeout_ms: None,
                ..
            })
        ));
        let ws =
            serde_json::json!({ "description": "deploys", "ws": { "url": "wss://example.com/s" } });
        assert!(matches!(
            tasks(&started, Some(&ws)),
            Some(agents::TaskEvent::Monitor { command, .. }) if command == "wss://example.com/s"
        ));
        let asked = serde_json::json!({ "claudeCode": { "toolName": "Monitor" } });
        assert_eq!(tasks(&asked, Some(&input)), None);
        let stop_input = serde_json::json!({ "task_id": "bh2p8u211" });
        let stopping = serde_json::json!({ "claudeCode": { "toolName": "TaskStop" } });
        assert_eq!(tasks(&stopping, Some(&stop_input)), None);
        let stopped = serde_json::json!({ "claudeCode": {
            "toolResponse": {
                "message": "Successfully stopped task: bh2p8u211 (while true; do sleep 30; echo slow; done)",
                "task_id": "bh2p8u211",
                "task_type": "local_bash",
            },
            "toolName": "TaskStop",
        }});
        assert_eq!(
            tasks(&stopped, Some(&stop_input)),
            Some(agents::TaskEvent::Stopped("bh2p8u211".into()))
        );
        let other = serde_json::json!({ "claudeCode": { "toolName": "Bash" } });
        assert_eq!(tasks(&other, None), None);
    }

    /// Subagents as the adapter reports them (0.115, traced; D-1091): a
    /// background launch by its input or its result, a subagent's update
    /// by its launch, and its handback with the report.
    #[test]
    fn reads_subagents() {
        let launch = serde_json::json!({ "claudeCode": { "toolName": "Agent" } });
        let s = subagents(&launch, Some(&serde_json::json!({ "description": "Look" })));
        assert!(s.launches && !s.background && s.parent.is_none());
        let s = subagents(
            &launch,
            Some(&serde_json::json!({ "run_in_background": true })),
        );
        assert!(s.launches && s.background);
        let started = serde_json::json!({ "claudeCode": { "toolName": "Agent",
            "toolResponse": { "isAsync": true, "status": "async_launched" } } });
        assert!(subagents(&started, None).background);
        let read = serde_json::json!({ "claudeCode": { "toolName": "Read",
            "parentToolUseId": "toolu_1" } });
        let s = subagents(&read, None);
        assert_eq!(s.parent.as_deref(), Some("toolu_1"));
        assert!(!s.launches && !s.hands_back);
        let back = serde_json::json!({ "claudeCode": { "toolName": "SubagentHandback",
            "parentToolUseId": "toolu_1" } });
        let s = subagents(&back, Some(&serde_json::json!({ "message": "Done." })));
        assert!(s.hands_back && !s.background);
        assert_eq!(s.report.as_deref(), Some("Done."));
        assert_eq!(s.parent.as_deref(), Some("toolu_1"));
    }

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
