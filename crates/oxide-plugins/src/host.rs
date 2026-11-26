//! Running a plugin's code (ADR 0018 §5, D-380): its WebAssembly
//! component on wasmtime, through `wit/oxide-plugin.wit`.
//!
//! - One engine for every plugin, with epoch interruption: a ticker
//!   thread advances it every 10 ms, and each call gets a deadline, so a
//!   plugin stuck in a loop is stopped and the IDE carries on.
//! - Each plugin has its own `Store`, made on its first call (on a worker
//!   thread). One call at a time per plugin. An instance that traps is
//!   dropped and the next call makes a fresh one (0.1 ms, D-043).
//! - WASI gives a component's std what it needs and nothing else: no
//!   files, network, environment or arguments.
//! - Compiled code is cached in the data folder (`plugin-cache/`), keyed
//!   by the component's bytes and the engine's compatibility hash:
//!   compiling takes tens of ms, loading the cache well under one.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

wasmtime::component::bindgen!({
    world: "plugin",
    path: "../../wit",
});

pub use oxide::plugin::types::{Edit, Severity};

const TICK: Duration = Duration::from_millis(10);
/// Deadlines, in ticks: an inspection runs after every pause in typing,
/// so it gets less than an action the user asked for.
pub const INSPECT_TICKS: u64 = 200;
pub const ACTION_TICKS: u64 = 500;

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.epoch_interruption(true);
        config.wasm_component_model(true);
        let engine = Engine::new(&config).expect("a wasmtime engine");
        let e = engine.clone();
        std::thread::Builder::new()
            .name("plugin clock".into())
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

/// A plugin instance's own state.
struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    plugin: String,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl oxide::plugin::types::Host for State {}

impl oxide::plugin::host::Host for State {
    fn log(&mut self, message: String) {
        eprintln!("plugin {}: {message}", self.plugin);
    }
}

/// A plugin's component, loaded on first use.
pub struct Code {
    plugin: String,
    file: PathBuf,
    cache: Option<PathBuf>,
    loaded: Mutex<Loaded>,
}

#[derive(Default)]
struct Loaded {
    pre: Option<PluginPre<State>>,
    instance: Option<(Store<State>, Plugin)>,
    /// Why it couldn't load (it isn't tried again this run).
    failed: Option<String>,
}

impl Code {
    /// `file` is the plugin's component; `cache` the folder for compiled
    /// code (none: compile each run).
    pub fn new(plugin: &str, file: PathBuf, cache: Option<PathBuf>) -> Self {
        Self {
            plugin: plugin.to_string(),
            file,
            cache,
            loaded: Mutex::new(Loaded::default()),
        }
    }

    fn component(&self) -> Result<Component, String> {
        let bytes =
            std::fs::read(&self.file).map_err(|e| format!("{}: {e}", self.file.display()))?;
        let engine = engine();
        let cached = self.cache.as_ref().map(|dir| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            bytes.hash(&mut h);
            engine.precompile_compatibility_hash().hash(&mut h);
            dir.join(format!("{}-{:016x}.cwasm", self.plugin, h.finish()))
        });
        if let Some(c) = &cached
            && c.is_file()
        {
            // SAFETY: the file was written by `serialize` on an engine with
            // the same compatibility hash (it's in the name), in the user's
            // own data folder.
            if let Ok(component) = unsafe { Component::deserialize_file(engine, c) } {
                return Ok(component);
            }
        }
        let component = Component::new(engine, &bytes).map_err(|e| format!("{e:#}"))?;
        if let Some(c) = &cached
            && let Ok(serialized) = component.serialize()
        {
            if let Some(d) = c.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(c, serialized);
        }
        Ok(component)
    }

    fn pre(&self) -> Result<PluginPre<State>, String> {
        let component = self.component()?;
        let mut linker = Linker::<State>::new(engine());
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:#}"))?;
        Plugin::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .map_err(|e| format!("{e:#}"))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|e| format!("{e:#}"))?;
        PluginPre::new(pre).map_err(|e| format!("{e:#}"))
    }

    /// Call into the plugin with a deadline of `ticks`.
    fn call<T>(
        &self,
        ticks: u64,
        f: impl FnOnce(&Plugin, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, String> {
        let mut l = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = &l.failed {
            return Err(e.clone());
        }
        if l.pre.is_none() {
            match self.pre() {
                Ok(p) => l.pre = Some(p),
                Err(e) => {
                    l.failed = Some(e.clone());
                    return Err(e);
                }
            }
        }
        if l.instance.is_none() {
            let mut store = Store::new(
                engine(),
                State {
                    wasi: WasiCtx::builder().build(),
                    table: ResourceTable::new(),
                    plugin: self.plugin.clone(),
                },
            );
            store.set_epoch_deadline(ticks);
            let pre = l.pre.as_ref().expect("made above");
            let instance = pre.instantiate(&mut store).map_err(|e| format!("{e:#}"))?;
            l.instance = Some((store, instance));
        }
        let (store, plugin) = l.instance.as_mut().expect("made above");
        store.set_epoch_deadline(ticks);
        match f(plugin, store) {
            Ok(v) => Ok(v),
            Err(e) => {
                // Never reuse an instance that trapped (D-043).
                l.instance = None;
                Err(format!("{e:#}"))
            }
        }
    }

    pub fn inspect(
        &self,
        inspection: &str,
        path: &Path,
        text: &str,
    ) -> Result<Vec<Problem>, String> {
        self.call(INSPECT_TICKS, |p, s| {
            p.call_inspect(s, inspection, &path.to_string_lossy(), text)
        })
    }

    pub fn run_action(
        &self,
        action: &str,
        context: &ActionContext,
    ) -> Result<ActionResult, String> {
        self.call(ACTION_TICKS, |p, s| p.call_run_action(s, action, context))?
    }
}
