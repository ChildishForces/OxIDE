//! Against a real `lldb-dap` (skipped, saying so, when there isn't one):
//! a Rust program compiled with debug info, a breakpoint, the stack, a
//! local's value, stepping, and the end.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::protocol::{self, SourceBreakpoint};
use super::*;

const PROGRAM: &str = "fn add(a: i32, b: i32) -> i32 {
    let sum = a + b;
    std::hint::black_box(sum);
    sum
}

fn main() {
    let numbers = vec![1, 2, 3];
    let total = add(numbers[0], 41);
    println!(\"total {total}\");
}
";

/// Compile `PROGRAM` with debug info into a temp folder.
fn program() -> Option<(PathBuf, PathBuf)> {
    let dir = std::env::temp_dir().join(format!("oxide-dap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;
    // Canonical, as the IDE's paths are: debug info records the path the
    // compiler was given, and breakpoints are matched against it.
    let dir = dir.canonicalize().ok()?;
    let src = dir.join("main.rs");
    std::fs::write(&src, PROGRAM).ok()?;
    let exe = dir.join("prog");
    let ok = Command::new("rustc")
        .args(["-g", "-C", "opt-level=0", "-o"])
        .arg(&exe)
        .arg(&src)
        .status()
        .ok()?
        .success();
    ok.then_some((src.canonicalize().ok()?, exe))
}

/// Messages until `want` matches one (returned), or `None` after 20 s.
fn until(c: &DapClient, mut want: impl FnMut(&DapEvent) -> bool) -> Option<DapEvent> {
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < end {
        if let Some(e) = c.wait(Duration::from_millis(200)) {
            if want(&e) {
                return Some(e);
            }
            if e == DapEvent::Closed {
                return None;
            }
        }
    }
    None
}

fn response(c: &DapClient, seq: u64) -> Value {
    match until(
        c,
        |e| matches!(e, DapEvent::Response { seq: s, .. } if *s == seq),
    ) {
        Some(DapEvent::Response {
            success,
            body,
            message,
            command,
            ..
        }) => {
            assert!(success, "{command} failed: {message:?}");
            body
        }
        other => panic!("no response to {seq}: {other:?}"),
    }
}

#[test]
fn a_breakpoint_the_stack_a_local_and_the_end() {
    let adapter = std::env::var_os("OXIDE_TEST_LLDB_DAP")
        .map(PathBuf::from)
        .or_else(|| find_adapter("lldb-dap"));
    let Some(adapter) = adapter else {
        eprintln!("no lldb-dap: skipped");
        return;
    };
    let Some((src, exe)) = program() else {
        eprintln!("no rustc: skipped");
        return;
    };
    let mut c = DapClient::spawn(&adapter, &[], || {}).unwrap();
    let init = c.request("initialize", protocol::initialize("lldb-dap"));
    response(&c, init);
    let launch = c.request(
        "launch",
        json!({ "program": exe, "cwd": exe.parent().unwrap(), "stopOnEntry": false }),
    );
    until(
        &c,
        |e| matches!(e, DapEvent::Event { event, .. } if event == "initialized"),
    )
    .expect("initialized");
    // Line 3, 1-based: inside `add`, after `sum` is set.
    let bp = c.request(
        "setBreakpoints",
        protocol::set_breakpoints(
            &src,
            &[SourceBreakpoint {
                line: 3,
                ..Default::default()
            }],
        ),
    );
    let set = protocol::breakpoints(&response(&c, bp));
    assert_eq!(set.len(), 1);
    let done = c.request("configurationDone", json!({}));
    response(&c, done);
    // (`launch`'s reply may come before or after `initialized`.)
    let _ = launch;
    let stop = until(
        &c,
        |e| matches!(e, DapEvent::Event { event, .. } if event == "stopped"),
    )
    .expect("stopped at the breakpoint");
    let DapEvent::Event { body, .. } = stop else {
        unreachable!()
    };
    let stopped = protocol::stopped(&body);
    assert_eq!(stopped.reason, "breakpoint");
    let thread = stopped.thread.expect("a thread");
    // The stack: add, called from main.
    let st = c.request("stackTrace", protocol::stack_trace(thread));
    let frames = protocol::stack_frames(&response(&c, st));
    assert!(frames[0].name.contains("add"), "{frames:?}");
    assert_eq!(frames[0].line, 3);
    assert_eq!(
        frames[0]
            .path
            .as_deref()
            .map(Path::canonicalize)
            .and_then(Result::ok),
        Some(src.clone())
    );
    assert!(frames.iter().any(|f| f.name.contains("main")));
    // Its locals: sum = 42.
    let sc = c.request("scopes", json!({ "frameId": frames[0].id }));
    let scopes = protocol::scopes(&response(&c, sc));
    let locals = scopes
        .iter()
        .find(|s| s.name.to_lowercase().contains("local"))
        .expect("locals");
    let vr = c.request(
        "variables",
        json!({ "variablesReference": locals.variables_reference }),
    );
    let vars = protocol::variables(&response(&c, vr));
    let sum = vars.iter().find(|v| v.name == "sum").expect("sum");
    assert_eq!(sum.value, "42");
    // Evaluate an expression in that frame.
    let ev = c.request(
        "evaluate",
        protocol::evaluate("a + b", Some(frames[0].id), protocol::EvalContext::Watch),
    );
    assert_eq!(protocol::evaluated(&response(&c, ev)).value, "42");
    // Step out to main, then run to the end.
    let out = c.request("stepOut", protocol::thread_args(thread));
    response(&c, out);
    until(
        &c,
        |e| matches!(e, DapEvent::Event { event, .. } if event == "stopped"),
    )
    .expect("stepped out");
    let cont = c.request("continue", protocol::thread_args(thread));
    response(&c, cont);
    let mut printed = String::new();
    until(&c, |e| {
        if let DapEvent::Event { event, body } = e {
            if event == "output" {
                printed.push_str(&protocol::output(body).1);
            }
            return event == "exited" || event == "terminated";
        }
        false
    })
    .expect("the program ended");
    let disc = c.request("disconnect", json!({ "terminateDebuggee": true }));
    let _ = until(
        &c,
        |e| matches!(e, DapEvent::Response { seq, .. } if *seq == disc),
    );
    let _ = printed; // stdout goes to the program's terminal, not always to `output`.
    let _ = std::fs::remove_dir_all(src.parent().unwrap());
}

/// Where a listening adapter says it is (D-416).
#[test]
fn listen_addresses() {
    use crate::listen_address;
    assert_eq!(
        listen_address("DAP server listening at: 127.0.0.1:52312").as_deref(),
        Some("127.0.0.1:52312")
    );
    assert_eq!(
        listen_address("listening on [::1]:4711.").as_deref(),
        Some("[::1]:4711")
    );
    assert_eq!(
        listen_address("localhost:9000").as_deref(),
        Some("localhost:9000")
    );
    assert_eq!(listen_address("version 1.2:3 at 10:30"), None);
    assert_eq!(listen_address("no address here"), None);
}

/// A real listening adapter, where one is installed: Delve, started to
/// listen on a free port, connected to over TCP, answering `initialize`.
#[test]
fn a_listening_adapter_answers_over_tcp() {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let Some(dlv) = crate::find_adapter("dlv")
        .or_else(|| home.map(|h| h.join("go/bin/dlv")).filter(|p| p.is_file()))
    else {
        eprintln!("no dlv here: skipped");
        return;
    };
    let mut c = crate::DapClient::start(
        &dlv,
        &["dap".into(), "--listen=127.0.0.1:0".into()],
        None,
        crate::Transport::Listens,
        || {},
    )
    .expect("starts and connects");
    let seq = c.request("initialize", crate::protocol::initialize("go"));
    let answer = std::iter::from_fn(|| c.wait(std::time::Duration::from_secs(10)))
        .find(|e| matches!(e, crate::DapEvent::Response { seq: s, .. } if *s == seq));
    assert!(
        matches!(
            answer,
            Some(crate::DapEvent::Response { success: true, .. })
        ),
        "{answer:?}"
    );
}

/// A failed request's reason: the structured error first.
#[test]
fn error_texts() {
    use crate::protocol::error_text;
    let body = serde_json::json!({ "error": {
        "format": "Failed to launch: {why}",
        "variables": { "why": "Go is too old" },
    } });
    assert_eq!(
        error_text(Some("Failed"), &body),
        "Failed to launch: Go is too old"
    );
    assert_eq!(error_text(Some("Failed"), &serde_json::json!({})), "Failed");
}

/// An adapter that's already running (D-466): connected to, its answers
/// read, and the connection closed when the client goes (which ends the
/// adapter's session).
#[test]
fn connects_to_a_running_adapter() {
    use std::io::{BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut r = BufReader::new(stream.try_clone().unwrap());
        let mut w = stream;
        let req = oxide_lsp::read_message(&mut r).unwrap().unwrap();
        assert_eq!(req["command"], "initialize");
        let resp = serde_json::json!({
            "seq": 1, "type": "response", "request_seq": req["seq"],
            "command": "initialize", "success": true, "body": {}
        });
        oxide_lsp::write_message(&mut w, &resp).unwrap();
        w.flush().unwrap();
        // The client going closes the connection.
        oxide_lsp::read_message(&mut r).ok().flatten().is_none()
    });
    let mut c = DapClient::connect(&addr, || {}).unwrap();
    let seq = c.request("initialize", protocol::initialize("test"));
    let got = c.wait(Duration::from_secs(5)).expect("an answer");
    assert!(matches!(got, DapEvent::Response { seq: s, success: true, .. } if s == seq));
    drop(c);
    assert!(server.join().unwrap(), "closed");
}

/// `readMemory`'s answer and `disassemble`'s (S14).
#[test]
fn memory_and_instructions_are_read() {
    use crate::protocol::{address, address_in, instructions, memory};
    let (at, bytes) = memory(&serde_json::json!({
        "address": "0x1000", "data": "AAEC/w==", "unreadableBytes": 2
    }))
    .unwrap();
    assert_eq!(at, 0x1000);
    assert_eq!(bytes, [Some(0), Some(1), Some(2), Some(255), None, None]);
    assert_eq!(address("0x1F"), Some(31));
    assert_eq!(address("42"), Some(42));
    assert_eq!(address_in("&p1::Todo 0x16fdfd4c8"), Some(0x16fdfd4c8));
    assert_eq!(address_in("3"), None);
    let i = instructions(&serde_json::json!({ "instructions": [
        { "address": "0x10", "instruction": "ret", "symbol": "a`main", "instructionBytes": "c0 03 5f d6" },
        { "instruction": "no address" }
    ] }));
    assert_eq!(i.len(), 1);
    assert_eq!((i[0].address, i[0].text.as_str()), (0x10, "ret"));
}
