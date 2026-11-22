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
