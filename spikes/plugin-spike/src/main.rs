//! Phase 0 plugin spike: WebAssembly component plugins on wasmtime
//! (PLAN §2.12, DECISIONS.md D-043).
//!
//! Loads the example inspection plugin (`plugins/todo-inspection`, built for
//! `wasm32-wasip2`) through the WIT interface in `wit/oxide-plugin.wit` and
//! measures what an IDE cares about:
//! - startup: compile vs. load a precompiled artifact, instantiate;
//! - call overhead and throughput vs. the same logic compiled natively;
//! - isolation: a plugin stuck in an infinite loop is interrupted by
//!   epoch-based preemption and the host carries on;
//! - memory per plugin instance.
//!
//! ```text
//! cargo build --release --target wasm32-wasip2 --manifest-path plugins/todo-inspection/Cargo.toml
//! cargo run --release -p plugin-spike [-- path/to/plugin.wasm]
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

wasmtime::component::bindgen!({
    world: "inspection",
    path: "../../wit",
});

use oxide::plugin::types::Severity;

/// Per-plugin host state: WASI context (plugins get no filesystem, network
/// or environment access; only what WASI needs for std to work) plus
/// the plugin's log lines.
struct PluginState {
    wasi: WasiCtx,
    table: ResourceTable,
    log: Vec<String>,
}

impl WasiView for PluginState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// The `types` interface has no functions, but bindgen still asks for an
/// (empty) host implementation.
impl oxide::plugin::types::Host for PluginState {}

impl oxide::plugin::host::Host for PluginState {
    fn log(&mut self, message: String) {
        self.log.push(message);
    }
}

fn new_store(engine: &Engine) -> Store<PluginState> {
    let mut store = Store::new(
        engine,
        PluginState {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            log: Vec::new(),
        },
    );
    // Each call gets this many epoch ticks (10 ms each) before it's
    // interrupted; reset before every call.
    store.set_epoch_deadline(TICKS_PER_CALL);
    store
}

const EPOCH_TICK: Duration = Duration::from_millis(10);
/// 500 ms budget per call before a plugin is considered stuck.
const TICKS_PER_CALL: u64 = 50;

/// The same inspection, compiled natively, for comparison.
fn native_inspect(text: &str) -> usize {
    let mut n = 0;
    for line in text.lines() {
        if let Some(c) = line.find("//") {
            n += ["TODO", "FIXME"]
                .iter()
                .filter(|m| line[c..].contains(*m))
                .count();
        }
        n += line.matches(".unwrap()").count();
    }
    n
}

fn sample_source(lines: usize) -> String {
    let mut s = String::new();
    for i in 0..lines {
        match i % 10 {
            0 => s.push_str("    // TODO: handle the error case properly\n"),
            3 => s.push_str("    let value = map.get(&key).unwrap().parse::<u32>().unwrap();\n"),
            7 => s.push_str("    // FIXME this allocates on every call\n"),
            _ => s.push_str(
                "    let total = items.iter().map(|x| x.weight * factor).sum::<f64>();\n",
            ),
        }
    }
    s
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn rss_mb() -> f64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

fn main() -> wasmtime::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        "plugins/todo-inspection/target/wasm32-wasip2/release/todo_inspection.wasm".into()
    });
    let wasm = std::fs::read(&path).map_err(|e| {
        wasmtime::format_err!("{path}: {e} (build the plugin first, see the module docs)")
    })?;
    println!("== plugin-spike ==");
    println!("plugin: {path} ({:.0} KB)", wasm.len() as f64 / 1024.0);

    let mut config = Config::new();
    config.epoch_interruption(true);
    let engine = Engine::new(&config)?;

    // Epoch ticker: the host's preemption clock for all plugins.
    let ticking = Arc::new(AtomicBool::new(true));
    {
        let (engine, ticking) = (engine.clone(), ticking.clone());
        std::thread::spawn(move || {
            while ticking.load(Ordering::Relaxed) {
                std::thread::sleep(EPOCH_TICK);
                engine.increment_epoch();
            }
        });
    }

    // ── Startup ──────────────────────────────────────────────────────────
    let t = Instant::now();
    let component = Component::new(&engine, &wasm)?;
    let compile = t.elapsed();
    let precompiled = component.serialize()?;
    let t = Instant::now();
    // SAFETY: the bytes were produced by `serialize` on this engine just
    // now. A real host would store them in a trusted cache directory.
    let component = unsafe { Component::deserialize(&engine, &precompiled)? };
    let load = t.elapsed();

    let mut linker = Linker::<PluginState>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    Inspection::add_to_linker::<PluginState, HasSelf<PluginState>>(&mut linker, |s| s)?;
    let pre = linker.instantiate_pre(&component)?;
    let pre = InspectionPre::new(pre)?;

    let t = Instant::now();
    let mut store = new_store(&engine);
    let plugin = pre.instantiate(&mut store)?;
    let instantiate = t.elapsed();
    println!(
        "startup: compile {:.1} ms · load precompiled {:.2} ms ({:.0} KB) · instantiate {:.3} ms",
        ms(compile),
        ms(load),
        precompiled.len() as f64 / 1024.0,
        ms(instantiate)
    );
    println!("name: {:?}", plugin.call_name(&mut store)?);

    // ── Correctness ──────────────────────────────────────────────────────
    let small = "fn main() {\n    // TODO: tidy\n    let x = parse().unwrap();\n}\n";
    let problems: Vec<Problem> = plugin.call_inspect(&mut store, "main.rs", small)?;
    for p in &problems {
        let sev = match p.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::WeakWarning => "weak warning",
        };
        println!(
            "    {}:{}-{} {sev}: {}",
            p.line + 1,
            p.start,
            p.end,
            p.message
        );
    }

    // ── Call overhead ────────────────────────────────────────────────────
    let iterations = 20_000;
    let t = Instant::now();
    for _ in 0..iterations {
        store.set_epoch_deadline(TICKS_PER_CALL);
        plugin.call_inspect(&mut store, "main.rs", small)?;
    }
    let per_call_wasm = t.elapsed() / iterations;
    let t = Instant::now();
    for _ in 0..iterations {
        std::hint::black_box(native_inspect(std::hint::black_box(small)));
    }
    let per_call_native = t.elapsed() / iterations;
    println!(
        "small file (4 lines, 2 problems): {:.2} µs per call via wasm vs {:.2} µs native",
        per_call_wasm.as_secs_f64() * 1e6,
        per_call_native.as_secs_f64() * 1e6
    );

    // ── Throughput ───────────────────────────────────────────────────────
    let big = sample_source(50_000);
    store.set_epoch_deadline(TICKS_PER_CALL);
    let t = Instant::now();
    let found = plugin.call_inspect(&mut store, "big.rs", &big)?.len();
    let wasm_big = t.elapsed();
    let t = Instant::now();
    let native_found = native_inspect(&big);
    let native_big = t.elapsed();
    assert_eq!(found, native_found, "plugin and native disagree");
    println!(
        "big file (50k lines, {:.1} MB, {found} problems): wasm {:.2} ms ({:.0} MB/s) vs native {:.2} ms",
        big.len() as f64 / 1e6,
        ms(wasm_big),
        big.len() as f64 / 1e6 / wasm_big.as_secs_f64(),
        ms(native_big)
    );

    // ── Isolation: a stuck plugin is interrupted ─────────────────────────
    store.set_epoch_deadline(TICKS_PER_CALL);
    let t = Instant::now();
    let result = plugin.call_inspect(&mut store, "evil.rs", "// __SPIN__\n");
    let stuck = t.elapsed();
    println!(
        "runaway plugin: interrupted after {:.0} ms ({}); log: {:?}",
        ms(stuck),
        match &result {
            Ok(_) => "NOT interrupted".to_string(),
            Err(e) => format!("trap: {}", e.root_cause()),
        },
        store.data().log
    );
    // A trapped instance must not be reused; a fresh one is cheap.
    let t = Instant::now();
    let mut store = new_store(&engine);
    let plugin = pre.instantiate(&mut store)?;
    let again = plugin.call_inspect(&mut store, "main.rs", small)?.len();
    println!(
        "recovered: new instance in {:.3} ms, works ({again} problems)",
        ms(t.elapsed())
    );

    // ── Memory per instance ──────────────────────────────────────────────
    let before = rss_mb();
    let mut stores = Vec::new();
    for _ in 0..100 {
        let mut store = new_store(&engine);
        let plugin = pre.instantiate(&mut store)?;
        plugin.call_inspect(&mut store, "main.rs", small)?;
        stores.push((store, plugin));
    }
    println!(
        "100 live instances: +{:.1} MB RSS (~{:.0} KB each)",
        rss_mb() - before,
        (rss_mb() - before) * 1024.0 / 100.0
    );

    ticking.store(false, Ordering::Relaxed);
    Ok(())
}
