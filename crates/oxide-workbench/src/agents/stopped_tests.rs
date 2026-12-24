//! Sessions that can't open, and agents that stop, are tried once and not
//! again until the next prompt: each used to be tried again every poll, for
//! ever, with a line in the log each time.
#![cfg(unix)]

use super::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A stand-in agent whose `cases` answer (`$id` the request's; `say`
/// prints), logging what it's sent, and an `Agents` in a folder of its own.
struct Bench {
    dir: PathBuf,
    tree: WidgetTree,
    agents: Agents,
}

impl Bench {
    fn new(name: &str, cases: &str, worktree: Option<&str>) -> Self {
        let dir = std::env::temp_dir().join(format!("oxide-stop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project")).unwrap();
        let script = format!(
            r#"echo started >> '{log}'
say() {{ printf '%s\n' "$1"; }}
ok() {{ say '{{"jsonrpc":"2.0","id":'$id',"result":'"$1"'}}'; }}
no() {{ say '{{"jsonrpc":"2.0","id":'$id',"error":{{"code":-32603,"message":"no such folder"}}}}'; }}
up() {{ say '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s9","update":'"$1"'}}}}'; }}
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{log}'
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) ok '{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true}},"agentInfo":{{"name":"fake"}}}}' ;;
    {cases}
  esac
done"#,
            log = dir.join("wire.log").display()
        );
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Ok(AgentCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script],
                env: Vec::new(),
            }),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes: &[],
            phone_modes_ask_less: &[],
        };
        let mut record = json!({
            "id": "s9", "agent": "fake", "title": "Earlier", "created": 1, "updated": 1
        });
        if let Some(w) = worktree {
            let at = dir.join(w);
            record["worktree"] = json!({
                "path": at, "branch": "oxide/x", "base": "0", "cwd": at,
                "repo": dir.join("project"),
            });
        }
        let store = dir.join("agents.json");
        std::fs::write(&store, json!([record]).to_string()).unwrap();
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(dir.join("project"), vec![agent], Some(store));
        agents.open_record(&mut tree, 0);
        Self { dir, tree, agents }
    }

    fn poll(&mut self) {
        self.agents.poll(&mut self.tree, Some(Arc::new(|| {})));
        std::thread::sleep(Duration::from_millis(5));
    }

    fn until(&mut self, f: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f(self) {
            assert!(Instant::now() < end, "timed out: {:?}", self.errors());
            self.poll();
        }
    }

    /// Polled on, as frames would: long enough for an agent to be started
    /// or asked again.
    fn go_on(&mut self) {
        let end = Instant::now() + Duration::from_millis(400);
        while Instant::now() < end {
            self.poll();
        }
    }

    fn errors(&self) -> Vec<String> {
        let notes = self.agents.chats[0].log.entries.iter();
        notes
            .filter_map(|e| match e {
                Entry::Note { text, error: true } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// How many of the lines the agent logged have `what`.
    fn sent(&self, what: &str) -> usize {
        let log = std::fs::read_to_string(self.dir.join("wire.log")).unwrap_or_default();
        log.lines().filter(|l| l.contains(what)).count()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        for rt in self.agents.runtimes.iter_mut().filter_map(Option::take) {
            rt.client.shutdown();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const LOADS: &str = r#"*'"session/load"'*)
      up '{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"Earlier"}}'
      ok '{}' ;;"#;

/// A session whose worktree is gone: said once, the agent not asked; its
/// next message kept, and sent once the folder is back.
#[test]
fn a_missing_worktree_is_said_once() {
    let cases = format!("{LOADS}\n*'\"session/prompt\"'*) ok '{{\"stopReason\":\"end_turn\"}}' ;;");
    let mut b = Bench::new("gone", &cases, Some("worktree"));
    b.until(|b| !b.errors().is_empty());
    b.go_on();
    let errors = b.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("isn't there any more"), "{errors:?}");
    assert_eq!((b.sent("started"), b.sent("session/")), (1, 0));
    let c = &b.agents.chats[0];
    assert!(b.tree.is_hidden(c.skeleton) && !b.tree.is_hidden(c.scroll));
    // Still gone: said again, once, for the message.
    b.agents.submit(0, "Go on".into(), Vec::new());
    b.until(|b| b.errors().len() == 2);
    b.go_on();
    assert_eq!((b.errors().len(), b.sent("session/")), (2, 0));
    assert_eq!(b.agents.chats[0].queued.len(), 1, "kept");
    // Back: loaded, then both sent.
    std::fs::create_dir_all(b.dir.join("worktree")).unwrap();
    b.agents.submit(0, "And this".into(), Vec::new());
    b.until(|b| b.sent("session/prompt") == 2);
    assert_eq!(b.sent("session/load"), 1);
    // Gone again under the open session: the message waits.
    b.until(|b| b.agents.chats[0].turn.is_none());
    std::fs::remove_dir_all(b.dir.join("worktree")).unwrap();
    b.agents.submit(0, "Third".into(), Vec::new());
    b.go_on();
    assert_eq!((b.errors().len(), b.sent("session/prompt")), (1, 2));
    assert_eq!(b.agents.chats[0].queued.len(), 1);
}

/// An agent that neither loads the session nor opens a new one: each asked
/// for once.
#[test]
fn a_session_that_cannot_open_is_asked_for_once() {
    let mut b = Bench::new("refused", "*'\"session/'*) no ;;", None);
    b.until(|b| b.errors().len() >= 2);
    b.go_on();
    assert_eq!(b.errors().len(), 2, "{:?}", b.errors());
    assert_eq!((b.sent("session/load"), b.sent("session/new")), (1, 1));
}

/// An agent that stops as the session loads isn't started again by itself;
/// the next prompt starts it.
#[test]
fn an_agent_that_stops_is_not_started_again() {
    let mut b = Bench::new("exits", "*'\"session/'*) exit 1 ;;", None);
    b.until(|b| !b.errors().is_empty());
    b.go_on();
    assert_eq!((b.errors().len(), b.sent("started")), (1, 1));
    b.agents.submit(0, "Again".into(), Vec::new());
    b.until(|b| b.sent("started") == 2 && b.errors().len() == 2);
    b.go_on();
    assert_eq!((b.errors().len(), b.sent("started")), (2, 2));
}

/// Loaded again after its agent stopped, a session's history is shown
/// once, not after what was there.
#[test]
fn a_reload_replaces_the_transcript() {
    let cases = format!("{LOADS}\n*'\"session/prompt\"'*) exit 1 ;;");
    let mut b = Bench::new("replay", &cases, None);
    b.until(|b| b.agents.chats[0].session.is_some());
    b.agents.submit(0, "Stop".into(), Vec::new());
    b.until(|b| b.errors().len() == 1);
    b.agents.submit(0, "Stop".into(), Vec::new());
    b.until(|b| b.sent("started") == 2 && b.errors().len() == 1 && b.sent("prompt\"") == 2);
    let entries = &b.agents.chats[0].log.entries;
    let earlier = entries
        .iter()
        .filter(|e| matches!(e, Entry::User { text, .. } if text.starts_with("Earlier")))
        .count();
    assert_eq!(earlier, 1);
}

/// An agent whose project's folder is gone can't start: tried once.
#[test]
fn an_agent_with_no_folder_is_tried_once() {
    let mut b = Bench::new("root", "", None);
    std::fs::remove_dir_all(b.dir.join("project")).unwrap();
    b.go_on();
    assert_eq!(b.errors().len(), 1, "{:?}", b.errors());
    assert!(b.errors()[0].contains("isn't there any more"));
    assert_eq!(b.sent("started"), 0);
}
