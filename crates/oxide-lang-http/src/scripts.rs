//! Response handler and pre-request scripts (D-830): IntelliJ's
//! JavaScript API, run by Boa compiled to a WebAssembly component
//! (`scripts/`, committed built in `scripts/dist/`) on wasmtime.
//!
//! The sandbox: each run gets a fresh instance in a `Store` of its own,
//! with WASI that has no files, network, environment or arguments (only
//! randomness and a clock); a deadline (`TIME_LIMIT`, wasmtime's epoch
//! interruption) and a memory limit (`MEMORY_LIMIT`). A script reaching
//! either, or crashing the engine, is a trap: the run says so and goes
//! on. The only thing a script asks of the IDE is a module's text, for
//! `import`, and only `.js`/`.mjs` files in the request file's folder or
//! the project are given.
//!
//! Variables set with `client.global.set` and headers set with
//! `client.global.headers.set` live for the session (until OxIDE quits),
//! per project, as IntelliJ's do (`Globals`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Map, Value, json};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

wasmtime::component::bindgen!({
    world: "scripts",
    path: "scripts/wit",
});

/// The engine, built by `scripts/build.sh`.
const WASM: &[u8] = include_bytes!("../scripts/dist/http_scripts.wasm");
/// What it was built from (checked by a test against the sources).
pub const SOURCES_SHA256: &str = include_str!("../scripts/dist/SOURCES.sha256");

const TICK: Duration = Duration::from_millis(10);
/// The longest a request's scripts may run (all of a pre-request's or a
/// handler's, together).
pub const TIME_LIMIT: Duration = Duration::from_secs(10);
/// The most memory a run's engine may hold.
pub const MEMORY_LIMIT: usize = 256 << 20;
/// The biggest module a script may import.
const MODULE_MAX: u64 = 4 << 20;

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.epoch_interruption(true);
        config.wasm_component_model(true);
        let engine = Engine::new(&config).expect("a wasmtime engine");
        let e = engine.clone();
        std::thread::Builder::new()
            .name("http scripts clock".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(TICK);
                    e.increment_epoch();
                }
            })
            .ok();
        engine
    })
}

/// The compiled component, linked: compiled once per run of OxIDE, and
/// kept compiled in the cache folder (a few hundred ms the first time,
/// about 2 ms after).
fn pre() -> Result<&'static ScriptsPre<State>, String> {
    static PRE: OnceLock<Result<ScriptsPre<State>, String>> = OnceLock::new();
    PRE.get_or_init(|| {
        let engine = engine();
        let cached = (!cfg!(test))
            .then(oxide_workbench::state::cache_dir)
            .flatten()
            .map(|d| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                SOURCES_SHA256.hash(&mut h);
                engine.precompile_compatibility_hash().hash(&mut h);
                d.join(format!("http-scripts-{:016x}.cwasm", h.finish()))
            });
        let mut component = None;
        if let Some(c) = cached.as_ref().filter(|c| c.is_file()) {
            // SAFETY: written by `serialize` below on an engine with the
            // same compatibility hash (it's in the name), in OxIDE's own
            // cache folder.
            component = unsafe { Component::deserialize_file(engine, c) }.ok();
        }
        let component = match component {
            Some(c) => c,
            None => {
                let c = Component::new(engine, WASM).map_err(|e| format!("{e:#}"))?;
                if let Some(path) = &cached
                    && let Ok(bytes) = c.serialize()
                {
                    if let Some(d) = path.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = std::fs::write(path, bytes);
                }
                c
            }
        };
        let mut linker = Linker::<State>::new(engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:#}"))?;
        Scripts::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .map_err(|e| format!("{e:#}"))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|e| format!("{e:#}"))?;
        ScriptsPre::new(pre).map_err(|e| format!("{e:#}"))
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Compile the engine ahead of a first run (a request file with scripts
/// opened), on a thread of its own.
pub fn warm_up() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("http scripts warm-up".into())
            .spawn(|| {
                let _ = pre();
            });
    });
}

struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: Limits,
    /// Folders modules may be imported from.
    allowed: Vec<PathBuf>,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

struct Limits {
    memory: usize,
    hit: bool,
}

impl wasmtime::ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let ok = desired <= self.memory;
        self.hit |= !ok;
        Ok(ok)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= 1_000_000)
    }
}

impl oxide::http_scripts::host::Host for State {
    fn load_module(&mut self, path: String) -> Result<String, String> {
        let p = PathBuf::from(&path);
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext, "js" | "mjs" | "cjs") {
            return Err(format!("{path} isn't a JavaScript file (.js, .mjs)"));
        }
        // Where it is (its folder's real path: no link leads out), asked
        // before whether it's there.
        let real = match std::fs::canonicalize(&p) {
            Ok(r) => r,
            Err(_) => p
                .parent()
                .and_then(|d| std::fs::canonicalize(d).ok())
                .map(|d| d.join(p.file_name().unwrap_or_default()))
                .unwrap_or_else(|| p.clone()),
        };
        if !self.allowed.iter().any(|a| real.starts_with(a)) {
            return Err(format!(
                "{path} is outside the project and the request file's folder"
            ));
        }
        let meta = std::fs::metadata(&real).map_err(|e| e.to_string())?;
        if meta.len() > MODULE_MAX {
            return Err(format!("{path} is over 4 MB"));
        }
        std::fs::read_to_string(&real).map_err(|e| format!("{path}: {e}"))
    }
}

/// A script to run: its text, where it is, and where in that file it
/// starts (1-based).
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub text: String,
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
    /// The file's `={% %}` block.
    pub shared: bool,
}

/// Where an error happened: the file and its 1-based line.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    pub message: String,
    pub path: Option<String>,
    pub line: Option<u32>,
}

/// A `client.test`'s result.
#[derive(Clone, Debug, PartialEq)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub message: Option<String>,
    /// Its `client.test` line.
    pub at: Option<(String, u32)>,
    /// Where it failed (an assertion's line).
    pub failed_at: Option<(String, u32)>,
}

/// Something a script did, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Log(String),
    Test(TestResult),
    Error(ScriptError),
}

/// What a run's scripts did and left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub events: Vec<Event>,
    pub globals: Map<String, Value>,
    pub global_headers: Vec<(String, String)>,
    /// The request's variables (`request.variables.set`).
    pub variables: Map<String, Value>,
    /// `client.exit()` was called.
    pub exited: bool,
    /// The error that stopped it (also among the events).
    pub error: Option<ScriptError>,
}

/// Run `scripts` with `state` (what the API reads: `kind`, `globals`,
/// `globalHeaders`, `environment`, `variables`, `request`, `response`,
/// `iteration`, `templateValues`). Modules may be imported from under
/// `allowed`. An `Err` is the engine's failure (its limits reached, a
/// trap): the scripts' own errors are in the outcome.
pub fn run(scripts: &[Source], state: Value, allowed: &[PathBuf]) -> Result<Outcome, String> {
    run_within(scripts, state, allowed, TIME_LIMIT)
}

fn run_within(
    scripts: &[Source],
    state: Value,
    allowed: &[PathBuf],
    limit: Duration,
) -> Result<Outcome, String> {
    let pre = pre()?;
    let input = json!({
        "scripts": scripts.iter().map(|s| json!({
            "source": s.text,
            "path": s.path.display().to_string(),
            "line": s.line,
            "column": s.column,
            "shared": s.shared,
        })).collect::<Vec<_>>(),
        "state": state,
    });
    let allowed = allowed
        .iter()
        .map(|a| std::fs::canonicalize(a).unwrap_or_else(|_| a.clone()))
        .collect();
    let mut store = Store::new(
        engine(),
        State {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            limits: Limits {
                memory: MEMORY_LIMIT,
                hit: false,
            },
            allowed,
        },
    );
    store.limiter(|s| &mut s.limits);
    store.set_epoch_deadline((limit.as_millis() / TICK.as_millis()) as u64);
    let started = std::time::Instant::now();
    let answer = pre
        .instantiate(&mut store)
        .and_then(|i| i.call_run(&mut store, &input.to_string()));
    let answer = match answer {
        Ok(a) => a,
        Err(e) => {
            return Err(if store.data().limits.hit {
                format!(
                    "The script used more than {} MB of memory and was stopped",
                    MEMORY_LIMIT >> 20
                )
            } else if started.elapsed() >= limit {
                format!(
                    "The script ran for more than {} s and was stopped",
                    limit.as_secs()
                )
            } else {
                format!("The script engine failed: {}", root_cause(&e))
            });
        }
    };
    let v: Value = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    if let Some(f) = v["fatal"].as_str() {
        return Err(format!("The script engine failed: {f}"));
    }
    let place = |p: &Value, l: &Value| -> Option<(String, u32)> {
        Some((p.as_str()?.to_string(), l.as_u64()? as u32))
    };
    let error_of = |e: &Value| ScriptError {
        message: e["message"].as_str().unwrap_or("").to_string(),
        path: e["path"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(str::to_string),
        line: e["line"].as_u64().map(|l| l as u32),
    };
    let events = v["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    if let Some(t) = e["log"].as_str() {
                        return Some(Event::Log(t.to_string()));
                    }
                    if let Some(t) = e.get("test") {
                        return Some(Event::Test(TestResult {
                            name: t["name"].as_str().unwrap_or("").to_string(),
                            passed: t["passed"].as_bool().unwrap_or(false),
                            message: t["message"].as_str().map(str::to_string),
                            at: place(&t["path"], &t["line"]),
                            failed_at: place(&t["failPath"], &t["failLine"]),
                        }));
                    }
                    e.get("error").map(|e| Event::Error(error_of(e)))
                })
                .collect()
        })
        .unwrap_or_default();
    let state = &v["state"];
    Ok(Outcome {
        events,
        globals: state["globals"].as_object().cloned().unwrap_or_default(),
        global_headers: state["globalHeaders"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default(),
        variables: state["variables"].as_object().cloned().unwrap_or_default(),
        exited: v["exited"].as_bool().unwrap_or(false),
        error: v["error"].is_object().then(|| error_of(&v["error"])),
    })
}

fn root_cause(e: &wasmtime::Error) -> String {
    match e.downcast_ref::<wasmtime::Trap>() {
        Some(t) => t.to_string(),
        None => e.root_cause().to_string(),
    }
}

/// A project's session globals (D-830): `client.global`'s variables and
/// headers, kept until OxIDE quits, as IntelliJ keeps them until it
/// restarts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Globals {
    pub vars: Map<String, Value>,
    pub headers: Vec<(String, String)>,
}

fn store() -> &'static Mutex<HashMap<PathBuf, Globals>> {
    static G: OnceLock<Mutex<HashMap<PathBuf, Globals>>> = OnceLock::new();
    G.get_or_init(Default::default)
}

/// Project `root`'s globals now.
pub fn globals(root: &Path) -> Globals {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(root)
        .cloned()
        .unwrap_or_default()
}

/// The globals of the project holding `file` (the deepest root that
/// holds it; a scratch's: the only project's when there's one).
pub fn globals_for_file(file: &Path) -> Globals {
    let g = store().lock().unwrap_or_else(|e| e.into_inner());
    g.iter()
        .filter(|(root, _)| file.starts_with(root))
        .max_by_key(|(root, _)| root.as_os_str().len())
        .or_else(|| (g.len() == 1).then(|| g.iter().next()).flatten())
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

/// The variables a file's scripts set (`client.global.set("name"`,
/// `request.variables.set("name"`), for completion: global ones and the
/// request's own.
pub fn names_set(text: &str) -> (Vec<String>, Vec<String>) {
    let find = |call: &str| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut rest = text;
        while let Some(i) = rest.find(call) {
            rest = &rest[i + call.len()..];
            let r = rest.trim_start();
            let Some(q) = r.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else {
                continue;
            };
            if let Some(end) = r[1..].find(q) {
                let n = r[1..1 + end].to_string();
                if !n.is_empty() && !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        out
    };
    (find("client.global.set("), find("request.variables.set("))
}

/// Keep what a run left as `root`'s globals.
pub fn set_globals(root: &Path, g: Globals) {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(root.to_path_buf(), g);
}

/// A variable's value as `{{name}}` writes it: a string as itself,
/// anything else as its JSON text.
pub fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(text: &str) -> Source {
        Source {
            text: text.into(),
            path: PathBuf::from("/p/api.http"),
            line: 5,
            column: 4,
            shared: false,
        }
    }

    /// The committed engine was built from the sources as they are: run
    /// `scripts/build.sh` after changing them.
    #[test]
    fn the_engine_is_built_from_its_sources() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts");
        let mut files = vec![
            dir.join("Cargo.toml"),
            dir.join("Cargo.lock"),
            dir.join("wit/scripts.wit"),
        ];
        let mut src: Vec<PathBuf> = std::fs::read_dir(dir.join("src"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        // As the shell's `src/*.rs src/*.js` lists them.
        src.sort();
        files.extend(
            src.iter()
                .filter(|p| p.extension().is_some_and(|e| e == "rs"))
                .cloned(),
        );
        files.extend(
            src.iter()
                .filter(|p| p.extension().is_some_and(|e| e == "js"))
                .cloned(),
        );
        let mut all = Vec::new();
        for f in files {
            all.extend(std::fs::read(&f).unwrap());
        }
        use sha2::Digest as _;
        let hex: String = sha2::Sha256::digest(&all)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hex,
            SOURCES_SHA256.trim(),
            "scripts/ changed: run scripts/build.sh"
        );
    }

    #[test]
    fn logs_tests_globals_and_errors() {
        let state = json!({
            "kind": "handler",
            "globals": {"old": "x"},
            "environment": {"host": "h"},
            "request": {"method": "GET", "url": "http://h/a", "urlRaw": "{{host}}/a", "headers": [{"name": "Accept", "raw": "*/*", "value": "*/*"}]},
            "response": {"status": 200, "headers": [["Content-Type", "application/json"], ["Set-Cookie", "s=1; Path=/"]], "contentType": {"mimeType": "application/json", "charset": "utf-8"}, "body": "{\"token\": \"abc\", \"items\": [1, 2]}", "bodyKind": "json"},
        });
        let o = run(
            &[src(r#"
client.log("status", response.status, request.url(), request.environment.get("host"));
client.global.set("token", response.body.token);
client.global.clear("old");
client.test("ok", function () { client.assert(response.status === 200, "not 200"); });
client.test("fails", () => {
    client.assert(response.body.items.length === 3, "two items");
});
client.log(jsonPath(response.body, "$.items[1]"), response.headers.valueOf("content-type"), response.cookiesByName("s")[0].value);
client.log(crypto.sha256().updateWithText("abc").digest().toHex());
client.log(new URLSearchParams({a: "1 2"}).toString(), btoa("hi"), atob("aGk="));
"#)],
            state,
            &[],
        )
        .unwrap();
        assert_eq!(o.error, None, "{:?}", o.events);
        assert_eq!(o.events[0], Event::Log("status 200 http://h/a h".into()));
        let Event::Test(t) = &o.events[1] else {
            panic!("{:?}", o.events)
        };
        assert!(t.passed);
        assert_eq!(t.at, Some(("/p/api.http".into(), 9)));
        let Event::Test(t) = &o.events[2] else {
            panic!("{:?}", o.events)
        };
        assert!(!t.passed);
        assert_eq!(t.message.as_deref(), Some("AssertionError: two items"));
        assert_eq!(t.at, Some(("/p/api.http".into(), 10)));
        assert_eq!(t.failed_at, Some(("/p/api.http".into(), 11)));
        assert_eq!(o.events[3], Event::Log("2 application/json 1".into()));
        assert_eq!(
            o.events[4],
            Event::Log("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into())
        );
        assert_eq!(o.events[5], Event::Log("a=1+2 aGk= hi".into()));
        assert_eq!(o.globals.get("token"), Some(&json!("abc")));
        assert!(!o.globals.contains_key("old"));
        // An error: its message and line; what came before is kept.
        let o = run(
            &[src("client.log(1);\nlet x = 1;\nx();")],
            json!({"kind": "pre"}),
            &[],
        )
        .unwrap();
        assert_eq!(o.events[0], Event::Log("1".into()));
        let e = o.error.unwrap();
        assert_eq!(e.message, "TypeError: not a callable function");
        assert_eq!((e.path.as_deref(), e.line), (Some("/p/api.http"), Some(7)));
        // A syntax error, and client.exit().
        let o = run(&[src("let = ;")], json!({"kind": "pre"}), &[]).unwrap();
        assert!(o.error.is_some());
        let o = run(
            &[src("client.log(1); client.exit(); client.log(2);")],
            json!({"kind": "pre"}),
            &[],
        )
        .unwrap();
        assert!(o.exited && o.error.is_none());
        assert_eq!(o.events, vec![Event::Log("1".into())]);
        // A pre-request script's variables.
        let o = run(
            &[src(
                r#"request.variables.set("id", [1, 2]); client.global.headers.set("X-A", "b");"#,
            )],
            json!({"kind": "pre"}),
            &[],
        )
        .unwrap();
        assert_eq!(o.variables.get("id"), Some(&json!([1, 2])));
        assert_eq!(o.global_headers, vec![("X-A".into(), "b".into())]);
    }

    /// The sandbox: a loop forever and a memory hog are stopped; nothing
    /// outside the allowed folders can be imported; nothing of the
    /// system is there to reach.
    #[test]
    fn limits_and_sandbox() {
        pre().unwrap();
        let t = std::time::Instant::now();
        let e = run_within(
            &[src("while (true) {}")],
            json!({"kind": "pre"}),
            &[],
            Duration::from_secs(1),
        )
        .unwrap_err();
        assert!(e.contains("more than 1 s"), "{e}");
        // Stopped, not left running: generous, for a loaded CI runner
        // (coverage-instrumented, its cores shared with other tests).
        let took = t.elapsed();
        assert!(took < Duration::from_secs(15), "{took:?}");
        let e = run(
            &[src(
                "let a = []; while (true) a.push('x'.repeat(1 << 20) + a.length);",
            )],
            json!({"kind": "pre"}),
            &[],
        )
        .unwrap_err();
        assert!(e.contains("memory"), "{e}");
        // What overflows Boa's parser's stack is a trap here, not a crash.
        let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
        assert!(run(&[src(&deep)], json!({"kind": "pre"}), &[]).is_err());
        let o = run(
            &[src("client.log(typeof require, typeof process, typeof fetch, typeof setTimeout, typeof XMLHttpRequest)")],
            json!({"kind": "pre"}),
            &[],
        )
        .unwrap();
        assert_eq!(
            o.events[0],
            Event::Log("undefined undefined undefined undefined undefined".into())
        );
        let dir = std::env::temp_dir().join(
            format!(
                "oxide-http-scripts-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            )
            .replace(
                |c: char| !c.is_ascii_alphanumeric() && c != '/' && c != '-',
                "",
            ),
        );
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        std::fs::write(
            dir.join("lib/util.js"),
            "export const twice = x => x * 2;\nexport default 'd';\n",
        )
        .unwrap();
        let mut s = src("import d, { twice } from './lib/util';\nclient.log(twice(21), d);");
        s.path = dir.join("api.http");
        let o = run(
            std::slice::from_ref(&s),
            json!({"kind": "pre"}),
            std::slice::from_ref(&dir),
        )
        .unwrap();
        assert_eq!(o.events, vec![Event::Log("42 d".into())]);
        // Outside the allowed folders, or not JavaScript: refused.
        let o = run(
            std::slice::from_ref(&s),
            json!({"kind": "pre"}),
            &[dir.join("other")],
        )
        .unwrap();
        assert!(o.error.unwrap().message.contains("outside"));
        let mut s2 = src("import x from '/etc/hosts.txt';");
        s2.path = dir.join("api.http");
        let o = run(&[s2], json!({"kind": "pre"}), std::slice::from_ref(&dir)).unwrap();
        assert!(o.error.unwrap().message.contains("isn't a JavaScript file"));
        // The file's shared block: its imports seen by the next script.
        let shared = Source {
            text: " import { twice } from \"./lib/util\" ".into(),
            path: dir.join("api.http"),
            line: 1,
            column: 3,
            shared: true,
        };
        let mut s3 = src("client.log(twice(2))");
        s3.path = dir.join("api.http");
        let o = run(
            &[shared, s3],
            json!({"kind": "pre"}),
            std::slice::from_ref(&dir),
        )
        .unwrap();
        assert_eq!(o.events, vec![Event::Log("4".into())]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod measure {
    use super::*;

    /// The engine's costs (D-830's numbers): `cargo test --release -p
    /// oxide-lang-http measure -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn costs() {
        let t = std::time::Instant::now();
        let p = pre().unwrap();
        eprintln!("compile and link: {:?}", t.elapsed());
        let c = Component::new(engine(), WASM).unwrap();
        let bytes = c.serialize().unwrap();
        let t = std::time::Instant::now();
        // SAFETY: serialized just now by the same engine.
        let _ = unsafe { Component::deserialize(engine(), &bytes) }.unwrap();
        eprintln!("load compiled ({} bytes): {:?}", bytes.len(), t.elapsed());
        let _ = p;
        let state = json!({"kind": "handler", "response": {"status": 200, "headers": [], "contentType": {}, "body": "{\"token\": \"abc\"}", "bodyKind": "json"}});
        let s = Source {
            text: "client.global.set('t', response.body.token); client.test('ok', () => client.assert(response.status === 200));".into(),
            path: PathBuf::from("/p/a.http"),
            line: 1,
            column: 1,
            shared: false,
        };
        for _ in 0..3 {
            let t = std::time::Instant::now();
            run(std::slice::from_ref(&s), state.clone(), &[]).unwrap();
            eprintln!("a typical handler: {:?}", t.elapsed());
        }
        let loop_src = Source {
            text: "let s = 0; for (let i = 0; i < 1e6; i++) s += i; client.log(s)".into(),
            ..s.clone()
        };
        let t = std::time::Instant::now();
        run(&[loop_src], json!({"kind": "pre"}), &[]).unwrap();
        eprintln!("a million iterations: {:?}", t.elapsed());
    }
}
