use super::*;

fn shared_with(pending: &[(RequestId, Pending)]) -> Shared {
    Shared {
        pending: Mutex::new(pending.iter().copied().collect()),
        next_id: AtomicI64::new(10),
        system_prompt: Default::default(),
        mcp_acp: Default::default(),
        mcp_http: Default::default(),
        mcp_sse: Default::default(),
    }
}

/// An agent's real answers (`initialize`, `session/new`), trimmed: its
/// name, that it loads sessions, its modes and its model setting.
#[test]
fn decodes_initialize_and_a_new_session() {
    let s = shared_with(&[(0, Pending::Initialize), (1, Pending::Session)]);
    let init: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,
        "agentCapabilities":{"promptCapabilities":{"image":true},"loadSession":true},
        "agentInfo":{"name":"some-agent","title":"Some Agent","version":"0.110.1"},
        "authMethods":[]}}"#,
    )
    .unwrap();
    assert_eq!(
        handle(&init, &s),
        Some(AcpEvent::Initialized {
            agent: AgentInfo {
                name: "some-agent".into(),
                title: Some("Some Agent".into()),
                version: Some("0.110.1".into()),
            },
            load_session: true,
            embedded_context: false,
            delete_session: false,
            fork_session: false,
            system_prompt: false,
            mcp_servers: false,
            auth_methods: Vec::new(),
        })
    );
    let new: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":1,"result":{"sessionId":"s1",
        "modes":{"currentModeId":"auto","availableModes":[
          {"id":"default","name":"Manual","description":"Always ask before making changes"},
          {"id":"plan","name":"Plan"}]},
        "configOptions":[{"id":"model","name":"Model","category":"model","type":"select",
          "currentValue":"opus","options":[{"value":"opus","name":"Opus"},
          {"group":"older","name":"Older","options":[{"value":"haiku","name":"Haiku"}]}]}]}}"#,
    )
    .unwrap();
    let Some(AcpEvent::Session {
        request,
        session_id,
        modes,
        config,
    }) = handle(&new, &s)
    else {
        panic!("a session");
    };
    assert_eq!((request, session_id.as_deref()), (1, Some("s1")));
    let modes = modes.unwrap();
    assert_eq!(modes.current, "auto");
    assert_eq!(modes.available[1].name, "Plan");
    assert_eq!(config[0].current, "opus");
    assert_eq!(config[0].choices.len(), 2, "groups flattened");
    // Answered once: a second answer with that id is dropped.
    assert_eq!(handle(&new, &s), None);
}

/// Updates: message chunks, a tool call with a diff and where it is, an
/// update to it, the plan, the mode, the title.
#[test]
fn decodes_session_updates() {
    let u = |json: &str| session_update(&serde_json::from_str::<Value>(json).unwrap());
    // A picture in your message, inline (D-1137): its bytes; one only
    // linked by URL, or broken, stays a mark.
    assert_eq!(
        u(
            r#"{"sessionUpdate":"user_message_chunk","content":{"type":"image",
            "mimeType":"image/png","data":"iVBORw=="}}"#
        ),
        SessionUpdate::UserImage {
            mime: "image/png".into(),
            data: vec![0x89, b'P', b'N', b'G'],
        }
    );
    assert_eq!(
        u(
            r#"{"sessionUpdate":"user_message_chunk","content":{"type":"image",
            "mimeType":"image/png","data":"","uri":"https://example.com/a.png"}}"#
        ),
        SessionUpdate::UserChunk("[image]".into())
    );
    assert_eq!(
        u(
            r#"{"sessionUpdate":"user_message_chunk","content":{"type":"image",
            "mimeType":"image/png","data":"not base64!"}}"#
        ),
        SessionUpdate::UserChunk("[image]".into())
    );
    assert_eq!(
        u(r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hi"}}"#),
        SessionUpdate::AgentChunk("Hi".into())
    );
    // The agent's own picture, inline: its bytes too.
    assert_eq!(
        u(
            r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"image",
            "mimeType":"image/png","data":"iVBORw=="}}"#
        ),
        SessionUpdate::AgentImage {
            mime: "image/png".into(),
            data: vec![0x89, b'P', b'N', b'G'],
        }
    );
    assert_eq!(
        u(
            r#"{"sessionUpdate":"compaction_update","compactionId":"k1","status":"failed",
            "error":"too big"}"#
        ),
        SessionUpdate::Compaction {
            id: "k1".into(),
            status: "failed".into(),
            error: Some("too big".into())
        }
    );
    let SessionUpdate::ToolCall(t) = u(r#"{"sessionUpdate":"tool_call","toolCallId":"c1",
        "title":"Edit main.rs","kind":"edit",
        "content":[{"type":"diff","path":"/p/main.rs","oldText":"a","newText":"b"},
                   {"type":"content","content":{"type":"text","text":"done"}}],
        "locations":[{"path":"/p/main.rs","line":3}]}"#)
    else {
        panic!("a tool call");
    };
    assert_eq!((t.kind.as_str(), t.status.as_str()), ("edit", "pending"));
    assert_eq!(
        t.content[0],
        ToolContent::Diff {
            path: "/p/main.rs".into(),
            old: Some("a".into()),
            new: "b".into()
        }
    );
    assert_eq!(t.locations, [(PathBuf::from("/p/main.rs"), Some(3))]);
    let SessionUpdate::ToolCallUpdate(p) =
        u(r#"{"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed"}"#)
    else {
        panic!("an update");
    };
    let mut t = t;
    t.apply(&p);
    assert_eq!(t.status, "completed");
    // A command's output and exit code (the terminal extension's `_meta`).
    let SessionUpdate::ToolCallUpdate(done) =
        u(r#"{"sessionUpdate":"tool_call_update","toolCallId":"c1",
        "_meta":{"terminal_output":{"terminal_id":"c1","data":"ok\n"},
                 "terminal_exit":{"terminal_id":"c1","exit_code":2,"signal":null}}}"#)
    else {
        panic!("an update");
    };
    t.apply(&done);
    assert_eq!((t.output.as_deref(), t.exit_code), (Some("ok\n"), Some(2)));
    assert_eq!(t.content.len(), 2, "content kept when not sent");
    assert_eq!(
        u(
            r#"{"sessionUpdate":"plan","entries":[{"content":"Read","priority":"high","status":"completed"}]}"#
        ),
        SessionUpdate::Plan(vec![PlanEntry {
            content: "Read".into(),
            priority: "high".into(),
            status: "completed".into()
        }])
    );
    assert_eq!(
        u(r#"{"sessionUpdate":"current_mode_update","currentModeId":"plan"}"#),
        SessionUpdate::ModeChanged("plan".into())
    );
    assert_eq!(
        u(r#"{"sessionUpdate":"session_info_update","title":"Fix it"}"#),
        SessionUpdate::Title(Some("Fix it".into()))
    );
    // Usage with its cost and an agent's own `_meta`, kept whole.
    let SessionUpdate::Usage {
        used,
        size,
        cost,
        meta,
    } = u(
        r#"{"sessionUpdate":"usage_update","used":24200,"size":1000000,
        "cost":{"amount":0.42,"currency":"USD"},
        "_meta":{"x/limits":{"five_hour":{"utilization":0.46}}}}"#,
    )
    else {
        panic!("usage");
    };
    assert_eq!((used, size), (24_200, 1_000_000));
    assert_eq!(cost, Some((0.42, "USD".into())));
    assert_eq!(meta["x/limits"]["five_hour"]["utilization"], 0.46);
    assert_eq!(
        u(r#"{"sessionUpdate":"something_new"}"#),
        SessionUpdate::Other("something_new".into())
    );
}

/// The agent's requests: permission (its options), reading and writing
/// files; and an error answer to ours.
#[test]
fn decodes_the_agents_requests() {
    let s = shared_with(&[(4, Pending::Prompt)]);
    let perm: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":"p7","method":"session/request_permission","params":{
        "sessionId":"s1","toolCall":{"toolCallId":"c1","title":"Run tests"},
        "options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},
                   {"optionId":"no","name":"Reject","kind":"reject_once"}]}}"#,
    )
    .unwrap();
    let Some(AcpEvent::Permission {
        id,
        tool_call,
        options,
        ..
    }) = handle(&perm, &s)
    else {
        panic!("a permission request");
    };
    assert_eq!(id, json!("p7"), "ids kept as sent");
    assert_eq!(tool_call.title.as_deref(), Some("Run tests"));
    assert_eq!(options[1].kind, "reject_once");
    let read: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":8,"method":"fs/read_text_file","params":{"sessionId":"s1","path":"/p/a.rs","line":2,"limit":1}}"#,
    )
    .unwrap();
    assert!(matches!(
        handle(&read, &s),
        Some(AcpEvent::ReadFile {
            line: Some(2),
            limit: Some(1),
            ..
        })
    ));
    let failed: Value =
        serde_json::from_str(r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"no"}}"#)
            .unwrap();
    assert_eq!(
        handle(&failed, &s),
        Some(AcpEvent::RequestFailed {
            request: 4,
            message: "no".into(),
            code: -32603,
        })
    );
    assert_eq!(slice_lines("a\nb\nc\n", Some(2), Some(1)), "b\n");
    assert_eq!(slice_lines("a\nb\n", None, None), "a\nb\n");
}

/// The transport, end to end, with a stand-in agent (a shell script): it
/// answers `initialize`, sends an update, then quits; the client hears
/// each, one message a line, then that it ended.
#[cfg(unix)]
#[test]
fn talks_to_an_agent_one_message_a_line() {
    let script = r#"read line
printf '%s\n' '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":false},"agentInfo":{"name":"fake"}}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}}}'
echo "bye" >&2"#;
    let cmd = AgentCommand {
        program: "sh".into(),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
    };
    let client = AcpClient::spawn(&cmd, Path::new("/"), ("test", "0"), || {}).unwrap();
    let mut events = Vec::new();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < end
        && !events.iter().any(|e| matches!(e, AcpEvent::Exited { .. }))
    {
        events.extend(client.events());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(matches!(&events[0], AcpEvent::Initialized { agent, .. } if agent.name == "fake"));
    assert_eq!(
        events[1],
        AcpEvent::Update {
            session_id: "s".into(),
            update: SessionUpdate::AgentChunk("hello".into()),
            meta: Value::Null,
            message_id: None,
        }
    );
    assert!(
        matches!(&events[2], AcpEvent::Exited { stderr } if stderr == "bye"),
        "{events:?}"
    );
}

/// A coding agent's questions as a form (`elicitation/create`, D-322), as
/// the Claude Code adapter sends them: a single and a multi-select
/// question, each with its "Other" box; and the agent withdrawing it.
#[test]
fn decodes_a_form_of_questions_and_its_withdrawal() {
    let s = shared_with(&[]);
    let ask: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":12,"method":"elicitation/create","params":{
        "mode":"form","sessionId":"s1","toolCallId":"t9",
        "message":"Please answer the following questions.",
        "requestedSchema":{"type":"object","properties":{
          "question_1":{"type":"array","title":"Checks","description":"Which checks?",
            "items":{"anyOf":[{"const":"Disk","title":"Disk"},{"const":"GPU","title":"GPU temps","description":"Slow"}]}},
          "question_0_custom":{"type":"string","title":"Other"},
          "question_0":{"type":"string","title":"Layout","description":"Which layout?",
            "oneOf":[{"const":"List","title":"List (Recommended)"},{"const":"Grid","title":"Grid"}]},
          "question_1_custom":{"type":"string","title":"Other"},
          "question_10":{"type":"boolean"}}}}}"#,
    )
    .unwrap();
    let Some(AcpEvent::Elicitation {
        id,
        tool_call_id,
        fields,
        ..
    }) = handle(&ask, &s)
    else {
        panic!("a form");
    };
    assert_eq!((id, tool_call_id.as_deref()), (json!(12), Some("t9")));
    let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "question_0",
            "question_0_custom",
            "question_1",
            "question_1_custom",
            "question_10"
        ],
        "in order, numbers as numbers"
    );
    assert_eq!(
        fields[0].kind,
        FieldKind::Choice {
            options: vec![
                ElicitOption {
                    value: "List".into(),
                    title: "List (Recommended)".into(),
                    description: None
                },
                ElicitOption {
                    value: "Grid".into(),
                    title: "Grid".into(),
                    description: None
                },
            ],
            multi: false
        }
    );
    assert!(
        matches!(&fields[2].kind, FieldKind::Choice { multi: true, options } if options[1].description.as_deref() == Some("Slow"))
    );
    assert_eq!(fields[1].kind, FieldKind::Text);
    assert_eq!(fields[4].kind, FieldKind::Bool);
    let gone: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":12}}"#,
    )
    .unwrap();
    assert_eq!(
        handle(&gone, &s),
        Some(AcpEvent::Withdrawn { id: json!(12) })
    );
}

/// MCP-over-ACP (D-368): the agent's `mcp/message` requests, and an
/// update's `_meta` passed on.
#[test]
fn decodes_mcp_requests_and_update_meta() {
    let s = shared_with(&[]);
    let req: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":7,"method":"mcp/message","params":{
        "sessionId":"s","serverId":"oxide-ide","requestId":3,"method":"tools/call",
        "params":{"name":"preview_status","arguments":{}},"toolCallId":"t1"}}"#,
    )
    .unwrap();
    assert_eq!(
        handle(&req, &s),
        Some(AcpEvent::McpRequest {
            id: json!(7),
            session_id: Some("s".into()),
            server_id: "oxide-ide".into(),
            method: "tools/call".into(),
            params: json!({ "name": "preview_status", "arguments": {} }),
            tool_call_id: Some("t1".into()),
        })
    );
    let update: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s",
        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"x"},
        "_meta":{"someAgent":{"parent":"p"}}}}}"#,
    )
    .unwrap();
    let Some(AcpEvent::Update { meta, .. }) = handle(&update, &s) else {
        panic!("an update")
    };
    assert_eq!(meta["someAgent"]["parent"], "p");
}

/// The trace hides MCP servers' environment and header values (D-867):
/// they hold tokens.
#[test]
fn the_trace_hides_mcp_servers_secrets() {
    let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "session/new", "params": {
        "cwd": "/p",
        "mcpServers": [
            {"name": "a", "command": "x", "args": [], "env": [{"name": "TOKEN", "value": "s3cret"}]},
            {"type": "http", "name": "b", "url": "http://h", "headers": [{"name": "Authorization", "value": "Bearer s3cret"}]},
        ],
    }});
    let shown = redacted(&msg).to_string();
    assert!(!shown.contains("s3cret"), "{shown}");
    assert!(shown.contains("TOKEN") && shown.contains("Authorization"));
    assert_eq!(redacted(&json!({"id": 2})), json!({"id": 2}));
}
