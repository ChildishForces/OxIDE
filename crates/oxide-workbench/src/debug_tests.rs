//! Debug sessions against a fake adapter (S14): a DAP server on a local
//! port, reached through `debugServer`, answering as a script says and
//! sending the events a test asks for.

use std::io::{BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// What the fake adapter answers a request with (its body).
pub(crate) type Answers = fn(&str, &Value) -> Value;

/// A fake debug adapter: one connection, its requests logged.
pub(crate) struct Fake {
    pub port: u16,
    log: Arc<Mutex<Vec<(String, Value)>>>,
    out: Arc<Mutex<Option<TcpStream>>>,
    seq: Arc<AtomicI64>,
}

fn send(out: &Mutex<Option<TcpStream>>, msg: &Value) {
    if let Some(w) = out.lock().unwrap().as_mut() {
        let _ = oxide_lsp::write_message(w, msg);
        let _ = w.flush();
    }
}

impl Fake {
    pub fn start(answers: Answers) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let out: Arc<Mutex<Option<TcpStream>>> = Arc::default();
        let seq = Arc::new(AtomicI64::new(1));
        let (l, o, q) = (log.clone(), out.clone(), seq.clone());
        std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            *o.lock().unwrap() = Some(stream.try_clone().unwrap());
            let mut r = BufReader::new(stream);
            while let Ok(Some(req)) = oxide_lsp::read_message(&mut r) {
                let command = req["command"].as_str().unwrap_or("").to_string();
                let args = req["arguments"].clone();
                l.lock().unwrap().push((command.clone(), args.clone()));
                let body = answers(&command, &args);
                let failed = body.get("fail").cloned();
                send(
                    &o,
                    &json!({
                        "seq": q.fetch_add(1, Ordering::SeqCst),
                        "type": "response",
                        "request_seq": req["seq"],
                        "command": command,
                        "success": failed.is_none(),
                        "message": failed,
                        "body": body,
                    }),
                );
                if command == "initialize" {
                    send(
                        &o,
                        &json!({ "seq": q.fetch_add(1, Ordering::SeqCst), "type": "event", "event": "initialized" }),
                    );
                }
            }
        });
        Self {
            port,
            log,
            out,
            seq,
        }
    }

    /// Send an event (`stopped`, `output`, `terminated`…).
    pub fn event(&self, event: &str, body: Value) {
        send(
            &self.out,
            &json!({
                "seq": self.seq.fetch_add(1, Ordering::SeqCst),
                "type": "event",
                "event": event,
                "body": body,
            }),
        );
    }

    /// The arguments of each `command` received, oldest first.
    /// Every request received, in order.
    pub fn log(&self) -> Vec<(String, Value)> {
        self.log.lock().unwrap().clone()
    }

    pub fn requests(&self, command: &str) -> Vec<Value> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| c == command)
            .map(|(_, a)| a.clone())
            .collect()
    }
}

/// A plan that connects to `fake` (named `name`).
pub(crate) fn plan(name: &str, fake: &Fake) -> (DebugPlan, AdapterSpec) {
    let port = fake.port;
    (
        DebugPlan {
            name: name.into(),
            language: "test",
            build: None,
            launch: Box::new(move |_| Ok(json!({ "debugServer": port }))),
            waits: None,
            hosted_by: None,
            reload: None,
            adapter: None,
            download: None,
        },
        AdapterSpec {
            command: String::new(),
            args: Vec::new(),
            transport: oxide_dap::Transport::Stdio,
            adapter_id: "test",
            launch: json!({}),
            offers_exceptions: false,
            console: Some(crate::language::DebugConsole {
                title: "Test",
                prompt: "(test) ",
            }),
            force_step_into: None,
            jump: None,
            continue_threads: None,
        },
    )
}

/// Poll `d` until `done` says so (or 5 s), gathering the effects.
pub(crate) fn poll_until(d: &mut Debug, mut done: impl FnMut(&Debug) -> bool) -> Vec<Effect> {
    let wake = Waker::new(|| {});
    let mut out = Vec::new();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        out.extend(d.poll(Some(&wake)));
        if done(d) || Instant::now() > end {
            return out;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Poll `d` for a moment: what's on its way arrives.
pub(crate) fn settle(d: &mut Debug) -> Vec<Effect> {
    let end = Instant::now() + Duration::from_millis(150);
    poll_until(d, |_| Instant::now() > end)
}

/// Answers as a small program would: two threads, `main` stopped in a
/// library frame (no source) above `app::main` in `main.rs` line 3, the
/// worker in `work.rs` line 7.
pub(crate) fn program(command: &str, args: &Value) -> Value {
    match command {
        "initialize" => json!({
            "supportsSetVariable": true,
            "supportsCompletionsRequest": true,
            "supportsDisassembleRequest": true,
            "supportsReadMemoryRequest": true,
            "supportsInstructionBreakpoints": true,
            "supportsSteppingGranularity": true,
        }),
        "threads" => json!({ "threads": [
            { "id": 1, "name": "main" }, { "id": 2, "name": "worker" }
        ] }),
        "stackTrace" if args["threadId"] == 2 => json!({ "stackFrames": [
            { "id": 20, "name": "app::work", "line": 7, "column": 1,
              "source": { "path": "/tmp/app/work.rs" } }
        ] }),
        "stackTrace" => json!({ "stackFrames": [
            { "id": 10, "name": "core::panicking::panic", "line": 0, "column": 0,
              "instructionPointerReference": "0x1000" },
            { "id": 11, "name": "app::main", "line": 3, "column": 1,
              "source": { "path": "/tmp/app/main.rs" }, "instructionPointerReference": "0x2008" }
        ] }),
        // 32 bytes from the address asked (plus the offset): 0, 1, 2…,
        // the fifth one counting reads (it changes between stops).
        "readMemory" => {
            use base64::Engine;
            static READS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
            let at = oxide_dap::protocol::address(args["memoryReference"].as_str().unwrap())
                .unwrap() as i64
                + args["offset"].as_i64().unwrap_or(0);
            let mut data: Vec<u8> = (0..32u8).collect();
            data[4] = READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            json!({
                "address": format!("0x{at:x}"),
                "data": base64::engine::general_purpose::STANDARD.encode(data),
                "unreadableBytes": 2,
            })
        }
        "evaluate" if args["expression"] == "buffer" => {
            json!({ "result": "0x0000000000004000", "memoryReference": "0x4000" })
        }
        "evaluate" if args["expression"] == "count" && args["context"] == "watch" => {
            json!({ "result": "3" })
        }
        "disassemble" => {
            let at =
                oxide_dap::protocol::address(args["memoryReference"].as_str().unwrap()).unwrap();
            let one = |a: u64, text: &str, sym: &str| json!({ "address": format!("0x{a:x}"), "instruction": text, "symbol": sym });
            json!({ "instructions": [
                one(at - 8, "stp x29, x30, [sp, #-0x10]!", "app`main"),
                one(at - 4, "mov x29, sp", "app`main"),
                one(at, "ldr x8, [sp, #0x10]", "app`main"),
                one(at + 4, "bl 0x3000", "app`main"),
                one(at + 8, "ret", "app`helper"),
            ] })
        }
        "scopes" => json!({ "scopes": [{ "name": "Locals", "variablesReference": 100 }] }),
        "variables" => {
            json!({ "variables": [{ "name": "x", "value": "1", "variablesReference": 0 }] })
        }
        "evaluate" => json!({ "result": "1", "variablesReference": 0 }),
        _ => json!({}),
    }
}

fn running(d: &Debug, name: &str) -> bool {
    d.sessions
        .iter()
        .any(|s| s.name == name && s.phase == Phase::Running)
}

/// Several sessions (S14): a tab each; one that stops becomes the one
/// shown, with its place; debugging a configuration again takes its
/// session's tab unless it may run in parallel; closing a tab ends its
/// session and shows the next.
#[test]
fn sessions_run_side_by_side_and_one_that_stops_is_shown() {
    let (a, b) = (Fake::start(program), Fake::start(program));
    let mut d = Debug::default();
    let wake = Waker::new(|| {});
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, false);
    let (p, s) = plan("B", &b);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A") && running(d, "B"));
    assert_eq!(d.sessions.len(), 2);
    assert_eq!(d.current, 1, "the newest is shown");
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    let fx = poll_until(&mut d, |d| d.stopped_at().is_some());
    assert_eq!(d.current, 0, "the session that stopped is shown");
    assert!(
        fx.contains(&Effect::Show(PathBuf::from("/tmp/app/main.rs"), 2)),
        "{fx:?}"
    );
    // B's tab: nothing stopped there.
    let fx = d.act(Request::SelectSession(1));
    assert_eq!(fx, [Effect::Resumed]);
    assert!(d.stopped_at().is_none());
    // A again: its tab, not a third.
    let a2 = Fake::start(program);
    let (p, s) = plan("A", &a2);
    d.start(p, s, &wake, false);
    assert_eq!(d.sessions.len(), 2);
    assert_eq!(d.current, 0);
    // In parallel: a tab of its own.
    let a3 = Fake::start(program);
    let (p, s) = plan("A", &a3);
    d.start(p, s, &wake, true);
    assert_eq!(d.sessions.len(), 3);
    assert_eq!(d.current, 2);
    // Closing the shown tab ends it; the one before it is shown.
    d.act(Request::CloseSession(2));
    assert_eq!(d.sessions.len(), 2);
    assert_eq!(d.current, 1);
    d.stop_all();
    assert!(!d.running());
}

/// Rerun (⌘R, S14): the configuration again in the same tab, even one
/// that may run in parallel.
#[test]
fn rerun_takes_its_sessions_tab() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let wake = Waker::new(|| {});
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, true);
    let (p, s) = plan("B", &a);
    d.start(p, s, &wake, true);
    d.act(Request::SelectSession(0));
    assert_eq!(d.act(Request::Rerun), [Effect::Rerun("A".into())]);
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, true);
    assert_eq!(d.sessions.len(), 2, "in A's tab");
    assert_eq!(d.current, 0);
}

/// Mute Breakpoints (S14): the shown session is sent no breakpoints and
/// they show grey; unmuted, they're sent again. It's the configuration's,
/// so its next session starts muted, unless Unmute Breakpoints on Session
/// Finish is on.
#[test]
fn muted_breakpoints_are_not_sent_and_show_grey() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let file = Path::new("/tmp/app/main.rs");
    d.breakpoints.toggle(file, 2);
    let wake = Waker::new(|| {});
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A"));
    let sent = |a: &Fake| {
        a.requests("setBreakpoints")
            .last()
            .map(|b| b["breakpoints"].as_array().map_or(0, Vec::len))
    };
    poll_until(&mut d, |_| sent(&a) == Some(1));
    assert_eq!(sent(&a), Some(1));
    assert_eq!(d.marks(file)[0].kind, BreakpointKind::Line);
    d.act(Request::Mute);
    poll_until(&mut d, |_| sent(&a) == Some(0));
    assert_eq!(sent(&a), Some(0), "muted: none");
    assert!(d.muted());
    assert_eq!(d.marks(file)[0].kind, BreakpointKind::Muted);
    // A breakpoint added while muted isn't sent either.
    d.breakpoints.toggle(file, 5);
    d.breakpoints_changed(file);
    settle(&mut d);
    assert_eq!(sent(&a), Some(0));
    d.act(Request::Mute);
    poll_until(&mut d, |_| sent(&a) == Some(2));
    assert_eq!(sent(&a), Some(2), "unmuted: both");
    // Muted, then the session ends: the next one of A starts muted.
    d.act(Request::Mute);
    d.stop();
    let a2 = Fake::start(program);
    let (p, s) = plan("A", &a2);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A"));
    poll_until(&mut d, |_| sent(&a2).is_some());
    assert!(d.muted(), "kept for the configuration");
    assert_eq!(sent(&a2), Some(0));
    // With Unmute Breakpoints on Session Finish: unmuted when it ends.
    d.act(Request::MoreChosen(MORE_UNMUTE_ON_STOP));
    assert!(d.unmute_on_stop);
    d.stop();
    assert!(!d.muted());
}

/// Show Execution Point (⌥F10, S14): from another thread's stack, back to
/// the thread that stopped, its top frame, shown in the editor.
#[test]
fn show_execution_point_goes_back_to_the_stopped_thread() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let wake = Waker::new(|| {});
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.threads.len() == 2)
    });
    poll_until(&mut d, |d| d.stopped_at().is_some());
    // The worker's stack.
    d.act(Request::Thread(1));
    poll_until(&mut d, |d| {
        d.stopped_at().map(|(p, _)| p) == Some(PathBuf::from("/tmp/app/work.rs"))
    });
    assert_eq!(d.session().and_then(|s| s.thread), Some(2));
    // Back: the main thread's stack is fetched again, and shown.
    let mut fx = d.act(Request::ShowExecutionPoint);
    fx.extend(poll_until(&mut d, |d| {
        d.stopped_at().map(|(p, _)| p) == Some(PathBuf::from("/tmp/app/main.rs"))
    }));
    assert_eq!(d.session().and_then(|s| s.thread), Some(1));
    assert!(
        fx.contains(&Effect::Show(PathBuf::from("/tmp/app/main.rs"), 2)),
        "{fx:?}"
    );
    // Another frame chosen, then back to the top one with source.
    d.act(Request::Frame(0));
    let fx = d.act(Request::ShowExecutionPoint);
    assert_eq!(fx, [Effect::Show(PathBuf::from("/tmp/app/main.rs"), 2)]);
    assert_eq!(d.session().map(|s| s.frame), Some(1));
}

/// Parallel Stacks (S22): at a stop every thread's stack is read; a frame
/// of another thread chosen shows that thread, its stack and the frame's
/// place.
#[test]
fn parallel_stacks_read_every_thread_and_choose_frames() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.all_stacks.len() == 2)
    });
    let s = d.session().unwrap();
    assert_eq!(s.all_stacks[&2][0].name, "app::work");
    let fx = d.act(Request::StackFrameOf(2, 0));
    let s = d.session().unwrap();
    assert_eq!(s.thread, Some(2));
    assert_eq!(s.frame, 0);
    assert!(
        fx.contains(&Effect::Show(PathBuf::from("/tmp/app/work.rs"), 6)),
        "{fx:?}"
    );
    // Running: none kept.
    d.act(Request::Resume);
    assert!(d.session().unwrap().all_stacks.is_empty());
}

/// lldb-dap's first `threads` answer after a stop can be stale (a
/// placeholder `Thread 1`, without the thread that stopped): asked again.
#[test]
fn a_stale_thread_list_is_asked_for_again() {
    static ASKED: AtomicI64 = AtomicI64::new(0);
    fn stale_first(command: &str, args: &Value) -> Value {
        if command == "threads" && ASKED.fetch_add(1, Ordering::SeqCst) == 0 {
            return json!({ "threads": [{ "id": 1, "name": "Thread 1" }] });
        }
        program(command, args)
    }
    let a = Fake::start(stale_first);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 2 }));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.all_stacks.len() == 2)
    });
    let s = d.session().unwrap();
    let names: Vec<&str> = s.threads.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["main", "worker"]);
    assert_eq!(a.requests("threads").len(), 2, "asked once more");
}

/// Inline values (S22): one that changed since the last stop in the same
/// function is marked; an inline watch shows at its line, evaluated at
/// each stop, and goes when removed.
#[test]
fn inline_values_mark_changes_and_show_inline_watches() {
    static COUNT: AtomicI64 = AtomicI64::new(3);
    fn changing(command: &str, args: &Value) -> Value {
        match command {
            "variables" if args["variablesReference"] != 7 => {
                let n = COUNT.load(Ordering::SeqCst);
                json!({ "variables": [
                    { "name": "count", "value": n.to_string(), "variablesReference": 0 },
                    { "name": "todo", "value": "{id:1}", "variablesReference": 0 }
                ] })
            }
            _ => rich(command, args),
        }
    }
    let src = rich_source();
    let text = RICH_TEXT;
    let a = Fake::start(changing);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.len() == 2));
    let parts = |d: &Debug| d.inline_value_parts(&src, text);
    let first = parts(&d);
    assert!(
        first.iter().flat_map(|v| &v.parts).all(|p| !p.changed),
        "{first:?}"
    );
    // On again, count changed.
    d.act(Request::Resume);
    COUNT.store(4, Ordering::SeqCst);
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.is_empty()));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.len() == 2));
    let now = parts(&d);
    let part = |name: &str| {
        now.iter()
            .flat_map(|v| &v.parts)
            .find(|p| p.expr == name)
            .cloned()
            .unwrap()
    };
    assert!(part("count").changed && part("count").text == "count: 4");
    assert!(!part("todo").changed);
    // An inline watch at line 1.
    d.add_inline_watch(&src, 1, "count * 2");
    poll_until(&mut d, |d| {
        d.session()
            .is_some_and(|s| !s.inline_watch_values.is_empty())
    });
    let with = parts(&d);
    let w = with.iter().find(|v| v.line == 1).unwrap();
    assert_eq!(w.parts.last().unwrap().text, "count * 2 = 1");
    assert!(
        a.requests("evaluate")
            .iter()
            .any(|e| e["expression"] == "count * 2")
    );
    assert!(d.remove_inline_watches(&src, 1));
    assert!(
        !parts(&d)
            .iter()
            .flat_map(|v| &v.parts)
            .any(|p| p.expr == "count * 2")
    );
}

/// Frozen threads (S22): Resume leaves them stopped: by DAP's
/// `singleThread` for each other thread where the adapter has it, else by
/// its console (its thread list, then its command for the others), else
/// all of them, said so. The picker shows each thread's state.
#[test]
fn frozen_threads_stay_stopped() {
    fn single(command: &str, args: &Value) -> Value {
        match command {
            "initialize" => json!({ "supportsSingleThreadExecutionRequests": true }),
            _ => program(command, args),
        }
    }
    fn listing(command: &str, args: &Value) -> Value {
        match command {
            "evaluate" if args["expression"] == "list" => {
                json!({ "result": "thread #1: tid = 0x1\nthread #2: tid = 0x2\n" })
            }
            _ => program(command, args),
        }
    }
    let wake = Waker::new(|| {});
    let stop = |f: &Fake, d: &mut Debug| {
        f.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
        poll_until(d, |d| d.session().is_some_and(|s| s.threads.len() == 2));
        poll_until(d, |d| d.stopped_at().is_some());
    };
    // The worker frozen, by DAP.
    let a = Fake::start(single);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A"));
    stop(&a, &mut d);
    d.act(Request::Thread(1));
    d.act(Request::FreezeThread);
    assert!(d.session().unwrap().frozen.contains(&2));
    d.act(Request::Resume);
    poll_until(&mut d, |_| !a.requests("continue").is_empty());
    assert_eq!(
        a.requests("continue"),
        [json!({ "threadId": 1, "singleThread": true })]
    );
    // By the console.
    let b = Fake::start(listing);
    let mut d = Debug::default();
    let (p, mut s) = plan("B", &b);
    s.continue_threads = Some(crate::language::ContinueThreads {
        list: "list",
        command: |l, ids| {
            assert!(l.contains("thread #2"));
            Some(format!("go {ids:?}"))
        },
    });
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "B"));
    stop(&b, &mut d);
    d.act(Request::Thread(1));
    d.act(Request::FreezeThread);
    d.act(Request::Resume);
    poll_until(&mut d, |_| {
        b.requests("evaluate")
            .iter()
            .any(|e| e["expression"] == "go [1]")
    });
    assert!(b.requests("continue").is_empty());
    // Neither: all resumed, said so.
    let c = Fake::start(program);
    let mut d = Debug::default();
    let (p, s) = plan("C", &c);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "C"));
    stop(&c, &mut d);
    d.act(Request::Thread(1));
    d.act(Request::FreezeThread);
    let fx = d.act(Request::Resume);
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::Notice(n) if n.contains("can't keep threads frozen")))
    );
    // Unfrozen again.
    stop(&c, &mut d);
    d.act(Request::Thread(1));
    d.act(Request::FreezeThread);
    assert!(d.session().unwrap().frozen.is_empty());
}

/// Evaluate's code fragment mode (S22): the field becomes a small
/// editor, its text kept; Enter makes a new line and ⌘Enter evaluates all
/// of it; switched back, the one-line field again.
#[test]
fn evaluate_takes_a_code_fragment() {
    use oxide_ui::kit::widgets::{Panel, TextField};
    let mut tree = WidgetTree::new();
    let root = tree.add(Panel::new(Style::default()));
    tree.set_root(root);
    let mut d = Debug::default();
    d.show_evaluate(&mut tree, Rect::new(10.0, 10.0, 100.0, 20.0), "x + 1");
    let field = d.eval.as_ref().unwrap().field;
    assert!(tree.get_mut_quiet::<TextField>(field).is_some());
    d.act(Request::EvalMode);
    d.sync_ui(&mut tree);
    let e = d.eval.as_ref().unwrap();
    assert!(e.fragment);
    let editor = e.field;
    let v = tree.get_mut::<EditorView>(editor).expect("an editor");
    assert_eq!(v.buffer.text(), "x + 1", "its text kept");
    let len = v.buffer.len_chars();
    v.buffer.set_caret(len, false);
    tree.set_focus(Some(editor));
    d.keys.borrow_mut().clear();
    tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
    tree.get_mut::<EditorView>(editor)
        .unwrap()
        .buffer
        .insert("y");
    assert!(
        d.keys.borrow().is_empty(),
        "Enter: a new line, not evaluated"
    );
    tree.perform_action(&EVALUATE_FRAGMENT);
    let keys: Vec<BoxKey> = d.keys.borrow().clone();
    assert_eq!(keys, [BoxKey::EvalEnter]);
    d.sync_ui(&mut tree);
    // Its keys are read where the window's ids are; here, as they'd be:
    let text = tree
        .get_mut_quiet::<EditorView>(editor)
        .unwrap()
        .buffer
        .text();
    assert_eq!(text, "x + 1\ny");
    // Back to an expression.
    d.act(Request::EvalMode);
    d.sync_ui(&mut tree);
    assert!(!d.eval.as_ref().unwrap().fragment);
    let f = d.eval.as_ref().unwrap().field;
    assert_eq!(
        tree.get_mut_quiet::<TextField>(f).unwrap().text(),
        "x + 1\ny"
    );
}

/// Evaluate in a window (S22): an Inspect window of the expression,
/// evaluated now and at each stop; several at once.
#[test]
fn expressions_evaluate_in_windows_of_their_own() {
    let a = Fake::start(rich);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.len() == 2));
    d.act(Request::EvaluateInWindow("count".into()));
    d.act(Request::EvaluateInWindow("todo".into()));
    poll_until(&mut d, |_| a.requests("evaluate").len() >= 2);
    let asked: Vec<String> = a
        .requests("evaluate")
        .iter()
        .map(|e| e["expression"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(
        asked.contains(&"count".into()) && asked.contains(&"todo".into()),
        "{asked:?}"
    );
    let s = d.session().unwrap();
    assert_eq!(s.inspect.len(), 2, "two windows");
    assert!(d.evaluating.len() == 2);
    // An empty one isn't opened.
    d.act(Request::EvaluateInWindow("  ".into()));
    assert_eq!(d.session().unwrap().inspect.len(), 2);
}

/// Set Execution Point (S22): DAP's `gotoTargets` then `goto` where the
/// adapter has them; else its console's jump, then the stack again.
#[test]
fn the_execution_point_is_set_by_goto_or_the_console() {
    fn with_goto(command: &str, args: &Value) -> Value {
        match command {
            "initialize" => json!({ "supportsGotoTargetsRequest": true }),
            "gotoTargets" => json!({ "targets": [{ "id": 77, "label": "line", "line": 5 }] }),
            _ => program(command, args),
        }
    }
    let a = Fake::start(with_goto);
    let mut d = Debug::default();
    let wake = Waker::new(|| {});
    let (p, s) = plan("A", &a);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.stopped_at().is_some());
    d.act(Request::SetExecutionPoint(
        PathBuf::from("/tmp/app/main.rs"),
        4,
    ));
    poll_until(&mut d, |_| !a.requests("goto").is_empty());
    let asked = a.requests("gotoTargets");
    assert_eq!(asked[0]["source"]["path"], "/tmp/app/main.rs");
    assert_eq!(asked[0]["line"], 5, "1-based");
    assert_eq!(
        a.requests("goto")[0],
        json!({ "threadId": 1, "targetId": 77 })
    );
    // Without `goto`: the console's command, then the frames again.
    let b = Fake::start(program);
    let mut d = Debug::default();
    let (p, mut s) = plan("B", &b);
    s.jump = Some(|path, line| format!("jump {} {}", path.display(), line + 1));
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "B"));
    b.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.stopped_at().is_some());
    d.act(Request::SetExecutionPoint(
        PathBuf::from("/tmp/app/main.rs"),
        4,
    ));
    // The jump's command, and then the frames again. Waited for in that
    // order: counting stack traces raced the stop's own (one per thread,
    // still arriving when `stopped_at` is set).
    let jumped_then_frames = || {
        let log = b.log();
        log.iter()
            .position(|(c, a)| {
                c == "evaluate"
                    && a["expression"] == "jump /tmp/app/main.rs 5"
                    && a["context"] == "repl"
            })
            .is_some_and(|i| log[i + 1..].iter().any(|(c, _)| c == "stackTrace"))
    };
    poll_until(&mut d, |_| jumped_then_frames());
    assert!(
        jumped_then_frames(),
        "the jump's command, then the frames again"
    );
    assert!(b.requests("gotoTargets").is_empty());
    // Neither: said so.
    let c = Fake::start(program);
    let mut d = Debug::default();
    let (p, s) = plan("C", &c);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "C"));
    c.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.stopped_at().is_some());
    let fx = d.act(Request::SetExecutionPoint(
        PathBuf::from("/tmp/app/main.rs"),
        4,
    ));
    assert!(fx.contains(&Effect::Notice(
        "This debugger can't set the execution point".into()
    )));
}

/// The source the `rich` program stops in (a real file, for the editor).
pub(crate) fn rich_source() -> PathBuf {
    std::env::temp_dir()
        .join(format!("oxide-debug-vars-{}", std::process::id()))
        .join("main.rs")
}

pub(crate) const RICH_TEXT: &str = "fn main() {\n    let count = 3;\n    let todo = Todo { id: 1 };\n    use_it(todo, count);\n}\n";

/// `program`, stopped in `rich_source` line 4, with a struct local whose
/// field opens, a local the adapter says where it's declared (DAP's
/// `locations`), and expressions for each.
pub(crate) fn rich(command: &str, args: &Value) -> Value {
    let path = rich_source().to_string_lossy().into_owned();
    match command {
        "stackTrace" => json!({ "stackFrames": [
            { "id": 11, "name": "app::main", "line": 4, "column": 5, "source": { "path": path } }
        ] }),
        "variables" if args["variablesReference"] == 7 => json!({ "variables": [
            { "name": "id", "value": "1", "type": "u64", "variablesReference": 0, "evaluateName": "todo.id" }
        ] }),
        "variables" => json!({ "variables": [
            { "name": "count", "value": "3", "type": "i32", "variablesReference": 0,
              "evaluateName": "count", "declarationLocationReference": 42 },
            { "name": "todo", "value": "{id:1}", "type": "app::Todo", "variablesReference": 7,
              "evaluateName": "todo" }
        ] }),
        "locations" if args["locationReference"] == 42 => json!({
            "source": { "path": path }, "line": 2, "column": 9
        }),
        "locations" => json!({ "fail": "no such location" }),
        "evaluate" if args["context"] == "repl" && args["expression"] == "nope" => {
            json!({ "fail": "error: 'nope' is not a valid command." })
        }
        "evaluate" if args["context"] == "repl" => {
            json!({ "result": format!("frame #0: app::main ({})", args["frameId"]) })
        }
        "completions" => json!({ "targets": [
            { "label": "frame" }, { "label": "finish", "text": "finish" }
        ] }),
        "evaluate" if args["expression"] == "todo" => {
            json!({ "result": "{id:2}", "type": "app::Todo", "variablesReference": 7 })
        }
        _ => program(command, args),
    }
}

/// The Variables menu's actions (S14) that the debugger answers itself:
/// Copy Value and Copy Name, Compare, Evaluate and Add to Watches with
/// the adapter's expression, Jump to Source by DAP's `locations` (else a
/// local's first mention, else no source), Jump to Type Source by the
/// type's name; watches removed and edited; an Inspect window's value
/// kept (closed) while the program runs and evaluated again at the next
/// stop.
#[test]
fn the_variables_menu_acts_on_its_row() {
    let a = Fake::start(rich);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.len() == 2));
    let row = |d: &Debug, name: &str| {
        d.session()
            .unwrap()
            .vars
            .iter()
            .position(|r| r.var.name == name)
            .unwrap()
    };
    let (count, todo) = (row(&d, "count"), row(&d, "todo"));
    let act = |d: &mut Debug, i: usize, id: usize| d.act(Request::RowAction(VarTree::Frame, i, id));
    assert_eq!(
        act(&mut d, count, ROW_COPY_VALUE),
        [Effect::CopyText("3".into())]
    );
    assert_eq!(
        act(&mut d, todo, ROW_COPY_NAME),
        [Effect::CopyText("todo".into())]
    );
    assert_eq!(
        act(&mut d, count, ROW_COMPARE),
        [Effect::CompareWithClipboard("3".into())]
    );
    assert_eq!(
        act(&mut d, todo, ROW_EVALUATE),
        [Effect::Evaluate("todo".into())]
    );
    assert_eq!(
        act(&mut d, todo, ROW_JUMP_TYPE),
        [Effect::GoToType("app::Todo".into())]
    );
    // Jump to Source: the adapter's place, else the local's mention.
    assert!(act(&mut d, count, ROW_JUMP_SOURCE).is_empty());
    let mut fx = poll_until(&mut d, |_| !a.requests("locations").is_empty());
    fx.extend(settle(&mut d));
    assert!(fx.contains(&Effect::GoTo(rich_source(), 1, 8)), "{fx:?}");
    assert_eq!(
        act(&mut d, todo, ROW_JUMP_SOURCE),
        [Effect::GoToLocal("todo".into())]
    );
    // A field: its own expression for watches; no source of its own.
    d.act(Request::Toggle(VarTree::Frame, todo));
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.len() == 3));
    let id = row(&d, "id");
    assert_eq!(
        act(&mut d, id, ROW_JUMP_SOURCE),
        [Effect::Notice("No source for 'id'".into())]
    );
    act(&mut d, id, ROW_ADD_WATCH);
    assert_eq!(d.watches, ["todo.id"]);
    // Watches: edited in place (as the menu's Edit Watch), removed.
    act(&mut d, 0, ROW_EDIT_WATCH);
    assert_eq!(d.edit_wanted, Some((EditKind::Watch, 0)));
    d.edit_wanted = None;
    d.act(Request::AddWatch("count".into()));
    act(&mut d, 0, ROW_REMOVE_ALL_WATCHES);
    assert!(d.watches.is_empty());
    settle(&mut d);
    // Inspect: its own tree, from the value.
    let todo = row(&d, "todo");
    act(&mut d, todo, ROW_INSPECT);
    let n = d.inspect_wanted.take().expect("a window to open");
    let tree = VarTree::Inspect(n);
    assert_eq!(d.session().unwrap().inspect[&n][0].var.value, "{id:1}");
    d.act(Request::Toggle(tree, 0));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.inspect[&n].len() == 2)
    });
    // Resumed: closed, nothing to open. Stopped again: evaluated again.
    d.act(Request::Resume);
    let rows = &d.session().unwrap().inspect[&n];
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].var.variables_reference, 0);
    a.event("stopped", json!({ "reason": "step", "threadId": 1 }));
    poll_until(&mut d, |d| {
        d.session()
            .is_some_and(|s| s.inspect[&n][0].var.value == "{id:2}")
    });
    assert_eq!(
        d.session().unwrap().inspect[&n][0].var.variables_reference,
        7
    );
    d.stop_all();
}

#[test]
fn a_locals_first_mention_is_its_declaration() {
    let text = "fn other() {\n    let todo = 0;\n}\nfn main() {\n    let count = 3;\n    let todo = Todo { id: 1 };\n    use_it(todo, count);\n}\n";
    assert_eq!(first_mention(text, 6, "app::main", "todo"), Some((5, 8)));
    assert_eq!(first_mention(text, 6, "app::main", "count"), Some((4, 8)));
    assert_eq!(first_mention(text, 6, "app::main", "todos"), None);
    assert_eq!(first_mention(text, 60, "app::main", "todo"), None);
}

#[test]
fn types_are_named_as_their_declarations() {
    let t = |s: &str| type_name(s);
    assert_eq!(t("app::Todo"), ("Todo".into(), "app".into()));
    assert_eq!(
        t("&mut alloc::vec::Vec<app::Todo, alloc::Global>"),
        ("Vec".into(), "alloc::vec".into())
    );
    assert_eq!(t("struct Point *"), ("Point".into(), String::new()));
    assert_eq!(t("Shop.Order"), ("Order".into(), "Shop".into()));
    assert_eq!(t("[i32; 4]"), (String::new(), String::new()));
    assert_eq!(t("i32"), ("i32".into(), String::new()));
}

/// The debugger console (S14): the adapter's own messages go there, the
/// program's to the Console; a line is echoed after the prompt and
/// evaluated in the stopped frame (DAP's `repl` context), its answer or
/// error under it; lines are kept for ↑↓; completions are asked for the
/// text as typed; Evaluate in Console shows its tab.
#[test]
fn the_console_evaluates_lines_and_completes() {
    let a = Fake::start(rich);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event(
        "output",
        json!({ "category": "console", "output": "Running initCommands:\nwarning: limited." }),
    );
    a.event(
        "output",
        json!({ "category": "stdout", "output": "hello\n" }),
    );
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.session().is_some_and(|s| s.vars.len() == 2));
    let s = d.session().unwrap();
    assert!(s.repl.contains("Running initCommands:"), "{}", s.repl);
    assert!(s.console.contains("hello") && !s.console.contains("initCommands"));
    assert!(d.console_ready());
    d.act(Request::ReplInput("frame info".into()));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.repl.contains("frame #0"))
    });
    assert!(
        d.session()
            .unwrap()
            .repl
            .contains("limited.\n(test) frame info"),
        "the echo on a line of its own"
    );
    let asked = a.requests("evaluate");
    let e = asked.iter().find(|e| e["context"] == "repl").unwrap();
    assert_eq!(e["expression"], "frame info");
    assert_eq!(e["frameId"], 11, "in the selected frame");
    assert!(
        d.session()
            .unwrap()
            .repl
            .ends_with("(test) frame info\nframe #0: app::main (11)\n"),
        "{}",
        d.session().unwrap().repl
    );
    d.act(Request::ReplInput("nope".into()));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.repl.contains("not a valid"))
    });
    assert_eq!(d.history, ["frame info", "nope"]);
    // Completions for the text as typed, the column after it.
    d.act(Request::ReplComplete("fr".into()));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.completions.is_some())
    });
    assert_eq!(a.requests("completions")[0]["column"], 3);
    let (text, items) = d.sessions[0].completions.take().unwrap();
    assert_eq!(text, "fr");
    assert_eq!(items[0], ("frame".to_string(), "frame".to_string()));
    // From the Variables menu: its tab shown, the expression evaluated.
    let count = d
        .session()
        .unwrap()
        .vars
        .iter()
        .position(|r| r.var.name == "count")
        .unwrap();
    d.act(Request::RowAction(
        VarTree::Frame,
        count,
        ROW_EVALUATE_IN_CONSOLE,
    ));
    assert_eq!(*d.tab.borrow(), 2);
    assert!(d.session().unwrap().repl.contains("(test) count\n"));
    d.stop_all();
}

/// The console's messages (S25): `console.group`s indented, where each
/// was logged as a link, an object's fields under it, and the kinds kept
/// for the filter.
#[test]
fn the_console_shows_groups_places_and_objects() {
    use crate::console::Kind;
    let a = Fake::start(rich);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event(
        "output",
        json!({ "category": "console", "output": "outer\n", "group": "start" }),
    );
    a.event(
        "output",
        json!({ "category": "console", "output": "inside\n", "source": { "path": "/p/app.js" }, "line": 7 }),
    );
    a.event(
        "output",
        json!({ "category": "console", "output": "", "group": "end" }),
    );
    a.event("output", json!({ "category": "stderr", "output": "bad\n", "source": { "path": "/p/app.js" }, "line": 9 }));
    a.event(
        "output",
        json!({ "category": "console", "output": "obj\n", "variablesReference": 1001 }),
    );
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| {
            s.repl_log
                .iter()
                .filter(|(k, _)| *k == Kind::System)
                .count()
                > 0
        })
    });
    let s = d.session().unwrap();
    assert!(
        s.repl.contains("▾ outer\n  inside  /p/app.js:7\n"),
        "{}",
        s.repl
    );
    assert!(s.repl.contains("\nbad  /p/app.js:9\n"), "{}", s.repl);
    assert!(
        s.repl_log
            .iter()
            .any(|(k, t)| *k == Kind::Err && t.starts_with("bad"))
    );
    let fields = s.repl_log.iter().find(|(k, _)| *k == Kind::System).unwrap();
    assert!(fields.1.starts_with("  "), "under it: {:?}", fields.1);
    d.stop_all();
}

/// The Disassembly view (S14): Show Disassembly asks for the selected
/// frame's instructions, the view shows them under their functions with
/// the one execution is at; a frame without source opens it; an
/// instruction breakpoint is sent and marked; steps from it are by
/// instruction; closing its tab stops it following.
#[test]
fn the_disassembly_view_follows_the_frame() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.stopped_at().is_some());
    assert_eq!(d.act(Request::ShowDisassembly), [Effect::ShowDisassembly]);
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.disassembly.is_some())
    });
    assert_eq!(a.requests("disassemble")[0]["memoryReference"], "0x2008");
    let mut tree = WidgetTree::new();
    let (w, new) = d.open_disassembly(&mut tree);
    assert!(new);
    d.sync_disassembly(&mut tree);
    let editor = d.disasm.as_ref().unwrap().editor;
    let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
    assert_eq!(
        e.buffer.text(),
        "app`main:\n    0x2000  stp x29, x30, [sp, #-0x10]!\n    0x2004  mov x29, sp\n    0x2008  ldr x8, [sp, #0x10]\n    0x200c  bl 0x3000\napp`helper:\n    0x2010  ret\n"
    );
    assert_eq!(e.execution_line(), Some(3), "at 0x2008");
    // An instruction breakpoint, sent and marked.
    d.act(Request::ToggleAddressBreakpoint(0x200c));
    settle(&mut d);
    assert_eq!(
        a.requests("setInstructionBreakpoints").last().unwrap()["breakpoints"],
        json!([{ "instructionReference": "0x200c" }])
    );
    d.sync_disassembly(&mut tree);
    let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
    assert_eq!(
        e.breakpoints().iter().map(|m| m.line).collect::<Vec<_>>(),
        [4]
    );
    // A frame without source: the view follows it.
    d.act(Request::Frame(0));
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| s.disassembly.is_some())
    });
    assert_eq!(
        a.requests("disassemble").last().unwrap()["memoryReference"],
        "0x1000"
    );
    // A step by instruction.
    d.act(Request::StepOverInstruction);
    settle(&mut d);
    let next = a.requests("next");
    assert_eq!(next.last().unwrap()["granularity"], "instruction");
    // Its tab closed: it no longer follows.
    tree.remove(w);
    d.sync_disassembly(&mut tree);
    assert!(d.disasm.is_none());
    assert!(!d.session().unwrap().follow_disassembly);
    d.stop_all();
}

/// The Memory View (S14): an address read from its start, an expression's
/// at its memory reference, one without an address said so; Later moves
/// the window; at each stop it's read again and the bytes that changed
/// marked; Show in Memory View shows its tab.
#[test]
fn the_memory_view_reads_and_marks_changes() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let (p, s) = plan("A", &a);
    d.start(p, s, &Waker::new(|| {}), false);
    poll_until(&mut d, |d| running(d, "A"));
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| d.stopped_at().is_some());
    let memory = |d: &Debug| d.session().unwrap().memory.clone().unwrap_or_default();
    d.act(Request::MemoryGo("0x3000".into()));
    poll_until(&mut d, |d| !memory(d).bytes.is_empty());
    let m = memory(&d);
    assert_eq!(m.start, 0x3000);
    assert_eq!(m.bytes.len(), 34, "32 read, 2 unreadable");
    assert_eq!((m.bytes[3], m.bytes[33]), (Some(3), None));
    assert!(m.changed.iter().all(|c| !c), "nothing changed yet");
    // A step: read again, its fifth byte changed.
    d.act(Request::StepOver);
    a.event("stopped", json!({ "reason": "step", "threadId": 1 }));
    poll_until(&mut d, |d| memory(d).changed.iter().any(|c| *c));
    let m = memory(&d);
    assert_eq!(
        m.changed
            .iter()
            .enumerate()
            .filter(|(_, c)| **c)
            .map(|(i, _)| i)
            .collect::<Vec<_>>(),
        [4]
    );
    // Later: 2 KiB on.
    d.act(Request::MemoryPage(1));
    poll_until(&mut d, |d| memory(d).start == 0x3800);
    assert_eq!(a.requests("readMemory").last().unwrap()["offset"], 2048);
    // An expression's memory reference; one with no address.
    d.act(Request::MemoryGo("buffer".into()));
    poll_until(&mut d, |d| memory(d).start == 0x4000);
    d.act(Request::MemoryGo("count".into()));
    poll_until(&mut d, |d| memory(d).message.contains("no address"));
    assert_eq!(memory(&d).message, "'count' has no address");
    // From the Variables menu: its tab (after the console's).
    d.act(Request::RowAction(VarTree::Frame, 0, ROW_SHOW_IN_MEMORY));
    assert_eq!(*d.tab.borrow(), 3);
    d.stop_all();
}

#[test]
fn memory_rows_show_hex_text_and_holes() {
    let g = MemoryGrid {
        memory: Memory {
            start: 0x1004,
            bytes: vec![Some(b'O'), Some(b'x'), Some(0), None],
            changed: vec![false, true, false, false],
            ..Default::default()
        },
    };
    assert_eq!(g.rows(), (0x1000, 1));
    let (text, changed) = g.row(0);
    assert_eq!(
        text,
        "0000000000001000              4f 78 00 ??                               Ox.?        "
    );
    assert_eq!(&text[changed[0].clone()], "78");
}

/// Attach to Process (S14): the adapter's `attach` is sent (not
/// `launch`), and Stop detaches, leaving the process running.
#[test]
fn an_attached_session_detaches() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let (mut p, s) = plan("sleep (42)", &a);
    let port = a.port;
    p.launch =
        Box::new(move |_| Ok(json!({ "debugServer": port, "request": "attach", "pid": 42 })));
    d.start(p, s, &Waker::new(|| {}), true);
    poll_until(&mut d, |d| running(d, "sleep (42)"));
    poll_until(&mut d, |_| !a.requests("attach").is_empty());
    assert_eq!(a.requests("attach")[0]["pid"], 42);
    assert!(a.requests("launch").is_empty());
    assert!(d.session().unwrap().attached);
    d.stop();
    poll_until(&mut d, |_| !a.requests("disconnect").is_empty());
    assert_eq!(a.requests("disconnect")[0]["terminateDebuggee"], false);
    assert!(d.session().unwrap().console.contains("Detached"));
}

/// Answers as `program` does, with breakpoints given ids (their line, or
/// 1000 more for those placed by file name) and values formatted.
fn with_ids(command: &str, args: &Value) -> Value {
    match command {
        "initialize" => {
            let mut v = program(command, args);
            v["supportsValueFormattingOptions"] = json!(true);
            v
        }
        "setBreakpoints" => {
            let by_name = !args["source"]["path"]
                .as_str()
                .unwrap_or("")
                .starts_with('/');
            let bps: Vec<Value> = args["breakpoints"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|b| {
                    let line = b["line"].as_i64().unwrap_or(0);
                    json!({ "id": line + if by_name { 1000 } else { 0 }, "verified": true })
                })
                .collect();
            json!({ "breakpoints": bps })
        }
        _ => program(command, args),
    }
}

/// S19's breakpoints: one waiting for another runs on until that one is
/// hit; one that doesn't suspend logs "Breakpoint reached", its message
/// (expressions evaluated) and the stack, then runs on; one removed once
/// hit goes; one by file name is sent by its name. A logging-only one is
/// the adapter's log message. Then Force Step Over (no breakpoints sent
/// for the step), Force Step Into (the language's commands around it),
/// Copy Stack and values in hex.
#[test]
fn breakpoints_wait_log_and_go_and_steps_are_forced() {
    let a = Fake::start(with_ids);
    let mut d = Debug::default();
    let file = Path::new("/tmp/app/main.rs");
    let add = |d: &mut Debug, line: usize| d.breakpoints.add(file, line, false);
    let master = add(&mut d, 1);
    let waits = add(&mut d, 4);
    let logs = add(&mut d, 7);
    let once = add(&mut d, 9);
    let quiet = add(&mut d, 11);
    let named = add(&mut d, 13);
    {
        let b = &mut d.breakpoints;
        b.get_mut(waits).unwrap().after = Some(master);
        let l = b.get_mut(logs).unwrap();
        l.suspend = false;
        l.log_hit = true;
        l.log_stack = true;
        l.log = Some("count is {count}".into());
        b.get_mut(once).unwrap().remove_once_hit = true;
        let q = b.get_mut(quiet).unwrap();
        q.suspend = false;
        q.log_hit = true;
        b.get_mut(named).unwrap().file_name_only = true;
    }
    d.prefs.hex = true;
    let wake = Waker::new(|| {});
    let (p, mut s) = plan("A", &a);
    s.force_step_into = Some(crate::language::ForceStepInto {
        before: vec!["`lift".into()],
        after: vec!["`restore".into()],
    });
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "A"));
    poll_until(&mut d, |_| a.requests("setBreakpoints").len() >= 2);
    let sets = a.requests("setBreakpoints");
    let by_path = sets
        .iter()
        .find(|s| s["source"]["path"] == "/tmp/app/main.rs")
        .unwrap();
    let lines: Vec<i64> = by_path["breakpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["line"].as_i64().unwrap())
        .collect();
    assert_eq!(lines, [2, 5, 8, 10, 12], "by path: all but the named one");
    let bp = |line: i64| {
        by_path["breakpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["line"] == line)
            .unwrap()
            .clone()
    };
    assert_eq!(bp(12)["logMessage"], "Breakpoint reached at main.rs:12");
    assert!(bp(8).get("logMessage").is_none(), "the IDE logs it");
    let by_name = sets
        .iter()
        .find(|s| s["source"]["path"] == "main.rs")
        .unwrap();
    assert_eq!(by_name["breakpoints"][0]["line"], 14);
    let stop = |a: &Fake, id: i64| {
        a.event(
            "stopped",
            json!({ "reason": "breakpoint", "threadId": 1, "hitBreakpointIds": [id] }),
        )
    };
    let continues = |a: &Fake| a.requests("continue").len();
    // The one waiting: run past.
    stop(&a, 5);
    poll_until(&mut d, |_| continues(&a) == 1);
    let effects = settle(&mut d);
    assert!(!effects.contains(&Effect::Stopped) && running(&d, "A"));
    // Its breakpoint: a stop; then the one waiting stops too.
    stop(&a, 2);
    let effects = poll_until(&mut d, |d| d.stopped());
    assert!(effects.contains(&Effect::AtBreakpoint));
    d.act(Request::Resume);
    a.event("continued", json!({ "threadId": 1 }));
    poll_until(&mut d, |d| !d.stopped());
    stop(&a, 5);
    poll_until(&mut d, |d| d.stopped());
    d.act(Request::Resume);
    a.event("continued", json!({ "threadId": 1 }));
    poll_until(&mut d, |d| !d.stopped());
    // Logging without suspending: its lines, then on.
    settle(&mut d);
    let before = continues(&a);
    stop(&a, 8);
    poll_until(&mut d, |d| {
        d.session()
            .is_some_and(|s| s.console.contains("Breakpoint reached"))
    });
    poll_until(&mut d, |_| continues(&a) == before + 1);
    assert_eq!(continues(&a), before + 1, "on again");
    let console = d.session().unwrap().console.clone();
    assert!(
        console.contains("Breakpoint reached at main.rs:8\ncount is 3\n\tpanic"),
        "{console}"
    );
    assert!(console.contains("\tmain:3, main.rs"), "{console}");
    // Removed once hit.
    stop(&a, 10);
    poll_until(&mut d, |d| d.stopped());
    assert!(d.breakpoints.list.iter().all(|b| b.id != once));
    // Copy Stack.
    poll_until(&mut d, |d| {
        d.session().is_some_and(|s| !s.frames.is_empty())
    });
    let copied = d.act(Request::CopyStack);
    let Some(Effect::CopyText(t)) = copied.first() else {
        panic!("{copied:?}")
    };
    assert!(
        t.starts_with("\"main\"\n") && t.contains("main:3, main.rs"),
        "{t}"
    );
    // Values in hex.
    poll_until(&mut d, |_| !a.requests("variables").is_empty());
    assert_eq!(
        a.requests("variables").last().unwrap()["format"]["hex"],
        true
    );
    // Force Step Over: no breakpoints for the step, all back at the stop.
    let n = a.requests("setBreakpoints").len();
    d.force(None);
    // The step, as the workbench runs the window's requests each frame.
    for r in d.take_requests() {
        d.act(r);
    }
    poll_until(&mut d, |_| !a.requests("next").is_empty());
    assert!(!a.requests("next").is_empty(), "stepped over");
    let sent = a.requests("setBreakpoints");
    assert!(
        sent[n..]
            .iter()
            .all(|s| s["breakpoints"].as_array().is_none_or(Vec::is_empty)),
        "{:?}",
        &sent[n..]
    );
    a.event("stopped", json!({ "reason": "step", "threadId": 1 }));
    poll_until(&mut d, |d| d.stopped());
    d.stopped_anywhere();
    let n2 = a.requests("setBreakpoints").len();
    poll_until(&mut d, |_| a.requests("setBreakpoints").len() > n2);
    assert!(
        a.requests("setBreakpoints")[n2..]
            .iter()
            .any(|s| s["breakpoints"].as_array().is_some_and(|b| !b.is_empty())),
        "back"
    );
    // Force Step Into: the commands around the step.
    d.act(Request::ForceStepInto);
    poll_until(&mut d, |_| !a.requests("stepIn").is_empty());
    poll_until(&mut d, |_| {
        a.requests("evaluate")
            .iter()
            .any(|e| e["expression"] == "`restore")
    });
    let log: Vec<String> = a
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|(c, a)| {
            c == "stepIn" || a["expression"].as_str().is_some_and(|e| e.starts_with('`'))
        })
        .map(|(c, a)| a["expression"].as_str().unwrap_or(c).to_string())
        .collect();
    assert_eq!(log, ["`lift", "stepIn", "`restore"]);
    d.stop();
}

/// The agents' debugger tools (S26) read a stopped session as text (the
/// stack, the frame's variables) and wait on Evaluate's answers.
#[test]
fn agents_read_a_stopped_session() {
    let a = Fake::start(program);
    let mut d = Debug::default();
    let wake = Waker::new(|| {});
    let (p, s) = plan("App", &a);
    d.start(p, s, &wake, false);
    poll_until(&mut d, |d| running(d, "App"));
    let t = crate::ide_tools_debug::state_text(d.session().unwrap(), Path::new("/tmp/app"));
    assert!(t.starts_with("Session ‘App’: running"), "{t}");
    a.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 }));
    poll_until(&mut d, |d| {
        d.session()
            .is_some_and(|s| s.phase == Phase::Stopped && s.vars.iter().any(|r| r.var.name == "x"))
    });
    let t = crate::ide_tools_debug::state_text(d.session().unwrap(), Path::new("/tmp/app"));
    assert!(t.contains("Session ‘App’: stopped (breakpoint)"), "{t}");
    assert!(t.contains("#1 app::main at main.rs:3"), "{t}");
    assert!(t.contains("x = 1"), "{t}");
    let before = d.eval_count();
    d.act(Request::Evaluate("x + 1".into()));
    poll_until(&mut d, |d| d.eval_count() != before);
    assert_eq!(d.eval_count(), before + 1);
    assert_eq!(d.session().unwrap().eval[0].var.value, "1");
    d.stop_all();
}
