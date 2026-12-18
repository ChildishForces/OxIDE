//! Running a plugin's code (ADR 0018 §5, D-380): its WebAssembly
//! component on wasmtime, through `wit/oxide-plugin.wit`.
//!
//! - A component implements one or more of the interface's worlds:
//!   `plugin` (inspections and actions) and `annotator` (1.1,
//!   D-1797046249). Each world it's called through gets an instance of
//!   its own, made on its first call, so a plugin with both keeps no state
//!   between them.
//! - One engine for every plugin, with epoch interruption: a ticker
//!   thread advances it every 10 ms, and each call gets a deadline, so a
//!   plugin stuck in a loop is stopped and the IDE carries on.
//! - Each plugin has its own `Store`, made on its first call (on a worker
//!   thread). One call at a time per plugin. An instance that traps is
//!   dropped and the next call makes a fresh one (0.1 ms, D-043).
//! - Each instance may use at most `MEMORY_LIMIT` of memory (a
//!   `ResourceLimiter` on its `Store`): growing past it fails, the call
//!   that needed it fails with a message saying so, and the instance is
//!   replaced, as one that traps is.
//! - WASI gives a component's std what it needs and nothing else: no
//!   files, network, environment or arguments.
//! - Compiled code is cached in the data folder (`plugin-cache/`), keyed
//!   by the component's bytes and the engine's compatibility hash:
//!   compiling takes tens of ms, loading the cache well under one.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

/// The world `plugin`: inspections and actions.
pub mod world_plugin {
    wasmtime::component::bindgen!({
        world: "plugin",
        path: "../../wit",
    });
}

/// The world `annotator` (1.1), sharing `plugin`'s types and host.
pub mod world_annotator {
    wasmtime::component::bindgen!({
        world: "annotator",
        path: "../../wit",
        with: {
            "oxide:plugin/types": crate::host::world_plugin::oxide::plugin::types,
            "oxide:plugin/host": crate::host::world_plugin::oxide::plugin::host,
        },
    });
}

/// The world `inspector` (1.3): inspections with quick fixes.
pub mod world_inspector {
    wasmtime::component::bindgen!({
        world: "inspector",
        path: "../../wit",
        with: {
            "oxide:plugin/types": crate::host::world_plugin::oxide::plugin::types,
            "oxide:plugin/host": crate::host::world_plugin::oxide::plugin::host,
        },
    });
}

/// The world `actions` (1.4): actions with an update step.
pub mod world_actions {
    wasmtime::component::bindgen!({
        world: "actions",
        path: "../../wit",
        with: {
            "oxide:plugin/types": crate::host::world_plugin::oxide::plugin::types,
            "oxide:plugin/host": crate::host::world_plugin::oxide::plugin::host,
        },
    });
}

use world_actions::{Actions, ActionsPre};
use world_annotator::{Annotator, AnnotatorPre};
use world_inspector::{Inspector, InspectorPre};
use world_plugin::oxide;
use world_plugin::{Plugin, PluginPre};

pub use oxide::plugin::types::{
    ActionContext, ActionEvent, ActionOutcome, ActionPlace, ActionResult, AnnotateContext,
    Annotation, Caret, Edit, FileEdit, Finding, Fix, GivenFile, InspectContext, NewFile,
    Presentation, Problem, Severity, Token,
};

const TICK: Duration = Duration::from_millis(10);
/// Deadlines, in ticks: an inspection runs after every pause in typing,
/// so it gets less than an action the user asked for.
pub const INSPECT_TICKS: u64 = 200;
pub const ACTION_TICKS: u64 = 500;
/// Annotators run after each parse, like inspections.
pub const ANNOTATE_TICKS: u64 = 200;
/// An action's update: 0.5 s. It runs whenever its context changes, so
/// one that's slow is a bug in it.
pub const UPDATE_TICKS: u64 = 50;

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

/// How much memory one instance of a plugin may use: 256 MB, as the
/// HTTP Client's scripts may. A plugin is handed a file's text at most,
/// so more is a leak or a runaway, and WASM would otherwise let it grow
/// to 4 GB of the IDE's memory.
pub const MEMORY_LIMIT: usize = 256 << 20;

/// What an instance may grow to, and whether it tried to go past it.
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

/// A plugin instance's own state.
struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: Limits,
    plugin: String,
    /// The plugins loaded with it (`host.plugin-active`).
    active: Arc<std::collections::HashSet<String>>,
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

    fn plugin_active(&mut self, id: String) -> bool {
        self.active.contains(&id)
    }
}

/// `Ok` if `file` is a regular file (through links): a FIFO, device or
/// folder at a component's path is refused before it's opened, as opening
/// a FIFO waits for a writer and would hold the Plugins page.
pub(crate) fn regular_file(file: &std::path::Path) -> Result<std::fs::File, String> {
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    // Opening a FIFO waits for a writer: not with O_NONBLOCK, which a
    // regular file's reads ignore. The type is then that of what was
    // opened, so a path swapped after a check can't slip by.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut open, libc::O_NONBLOCK);
    let f = open.open(file).map_err(|e| e.to_string())?;
    match f.metadata() {
        Ok(m) if m.is_file() => Ok(f),
        Ok(_) => Err("not a regular file".to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// A component's bytes, or why they couldn't be read: read once, when
/// its plugin is found, and shared by every window built from that list,
/// so the code that runs is the code beside the manifest that was read,
/// even if Install from Disk replaces the folder before Apply Now.
#[derive(Clone)]
pub struct ComponentBytes(Arc<Result<Vec<u8>, String>>);

impl ComponentBytes {
    /// The file's bytes, or why they aren't a component: it can't be read,
    /// or it isn't a WebAssembly component (a core module, or no WASM at
    /// all). Whether it compiles is found when it's first used.
    pub fn read(file: &std::path::Path) -> Self {
        use std::io::Read;
        Self(Arc::new(
            regular_file(file)
                .and_then(|mut f| {
                    let mut b = Vec::new();
                    f.read_to_end(&mut b).map(|_| b).map_err(|e| e.to_string())
                })
                .and_then(|b| {
                    // `\0asm`, then a component's version and layer (a core
                    // module's layer is 0).
                    if b.len() >= 8 && b[..4] == *b"\0asm" && b[6..8] == [1, 0] {
                        Ok(b)
                    } else {
                        Err("not a WebAssembly component".to_string())
                    }
                })
                .map_err(|e| format!("{}: {e}", file.display())),
        ))
    }

    /// Why the file isn't a component, as [`Self::read`] would say, from
    /// its header alone: for a plugin that's off, without reading all of
    /// its code.
    pub fn check(file: &std::path::Path) -> Option<String> {
        use std::io::Read;
        let mut head = Vec::with_capacity(8);
        let read = regular_file(file)
            .and_then(|f| f.take(8).read_to_end(&mut head).map_err(|e| e.to_string()));
        let why = match read {
            Err(e) => e,
            Ok(_) if head.len() == 8 && head[..4] == *b"\0asm" && head[6..8] == [1, 0] => {
                return None;
            }
            Ok(_) => "not a WebAssembly component".to_string(),
        };
        Some(format!("{}: {why}", file.display()))
    }

    /// Why it can't run, if it can't.
    pub fn error(&self) -> Option<&str> {
        self.0.as_ref().as_ref().err().map(String::as_str)
    }
}

impl std::fmt::Debug for ComponentBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &*self.0 {
            Ok(b) => write!(f, "ComponentBytes({} bytes)", b.len()),
            Err(e) => write!(f, "ComponentBytes(Err({e:?}))"),
        }
    }
}

/// A plugin's component, loaded on first use.
pub struct Code {
    plugin: String,
    /// The component's bytes, read with its manifest: what runs is what
    /// was activated, even if Install from Disk has replaced the folder
    /// since (it applies after Apply Now).
    bytes: ComponentBytes,
    cache: Option<PathBuf>,
    /// Each instance's memory limit ([`MEMORY_LIMIT`]).
    memory_limit: usize,
    /// The plugins loaded with it, for `host.plugin-active`.
    active: Arc<std::collections::HashSet<String>>,
    /// The component, compiled or loaded once for every world.
    component: Mutex<Option<Result<Component, String>>>,
    plugin_world: Mutex<Loaded<PluginPre<State>, Plugin>>,
    annotator_world: Mutex<Loaded<AnnotatorPre<State>, Annotator>>,
    inspector_world: Mutex<Loaded<InspectorPre<State>, Inspector>>,
    /// Whether the component exports the world `inspector`, found once.
    has_inspector: OnceLock<bool>,
    actions_world: Mutex<Loaded<ActionsPre<State>, Actions>>,
    /// Whether it exports the world `actions`, found once.
    has_actions: OnceLock<bool>,
}

/// One world's instance of the component.
struct Loaded<P, I> {
    pre: Option<P>,
    instance: Option<(Store<State>, I)>,
    /// Why it couldn't load (it isn't tried again this run).
    failed: Option<String>,
}

impl<P, I> Default for Loaded<P, I> {
    fn default() -> Self {
        Self {
            pre: None,
            instance: None,
            failed: None,
        }
    }
}

impl Code {
    /// `bytes` are the plugin's component; `cache` the folder for
    /// compiled code (none: compile each run).
    pub fn new(plugin: &str, bytes: ComponentBytes, cache: Option<PathBuf>) -> Self {
        Self {
            plugin: plugin.to_string(),
            bytes,
            cache,
            memory_limit: MEMORY_LIMIT,
            active: Arc::default(),
            component: Mutex::new(None),
            plugin_world: Mutex::new(Loaded::default()),
            annotator_world: Mutex::new(Loaded::default()),
            inspector_world: Mutex::new(Loaded::default()),
            has_inspector: OnceLock::new(),
            actions_world: Mutex::new(Loaded::default()),
            has_actions: OnceLock::new(),
        }
    }

    /// The plugins loaded with it, which `host.plugin-active` answers
    /// about.
    pub fn with_active(mut self, active: Arc<std::collections::HashSet<String>>) -> Self {
        self.active = active;
        self
    }

    /// Each instance's memory limit, in place of [`MEMORY_LIMIT`] (tests).
    pub fn with_memory_limit(mut self, bytes: usize) -> Self {
        self.memory_limit = bytes;
        self
    }

    /// The component, compiled (or loaded from the cache) on first use.
    fn component(&self) -> Result<Component, String> {
        let mut c = self.component.lock().unwrap_or_else(|e| e.into_inner());
        c.get_or_insert_with(|| self.compile()).clone()
    }

    fn compile(&self) -> Result<Component, String> {
        let bytes = self.bytes.0.as_ref().as_ref().map_err(Clone::clone)?;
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
        let component = Component::new(engine, bytes).map_err(|e| format!("{e:#}"))?;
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

    /// The component linked against the host's imports (WASI and
    /// `host`), ready to check against a world's exports.
    fn linked(&self) -> Result<wasmtime::component::InstancePre<State>, String> {
        let component = self.component()?;
        let mut linker = Linker::<State>::new(engine());
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:#}"))?;
        Plugin::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .map_err(|e| format!("{e:#}"))?;
        linker
            .instantiate_pre(&component)
            .map_err(|e| format!("{e:#}"))
    }

    /// Call into the plugin through the world `plugin`, with a deadline of
    /// `ticks`.
    fn call<T>(
        &self,
        ticks: u64,
        f: impl FnOnce(&Plugin, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, String> {
        self.call_in(
            &self.plugin_world,
            ticks,
            |pre| PluginPre::new(pre).map_err(|e| format!("{e:#}")),
            |pre, store| pre.instantiate(store),
            f,
        )
    }

    /// Call into the plugin through the world a slot is for: its
    /// instance made on first use (`pre` checks the component exports the
    /// world), and dropped if the call traps (D-043).
    fn call_in<P, I, T>(
        &self,
        slot: &Mutex<Loaded<P, I>>,
        ticks: u64,
        pre: impl FnOnce(wasmtime::component::InstancePre<State>) -> Result<P, String>,
        instantiate: impl FnOnce(&P, &mut Store<State>) -> wasmtime::Result<I>,
        f: impl FnOnce(&I, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<T, String> {
        let mut l = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = &l.failed {
            return Err(e.clone());
        }
        if l.pre.is_none() {
            match self.linked().and_then(pre) {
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
                    limits: Limits {
                        memory: self.memory_limit,
                        hit: false,
                    },
                    plugin: self.plugin.clone(),
                    active: self.active.clone(),
                },
            );
            store.limiter(|s| &mut s.limits);
            store.set_epoch_deadline(ticks);
            let pre = l.pre.as_ref().expect("made above");
            let instance = instantiate(pre, &mut store).map_err(|e| self.failure(&store, e))?;
            l.instance = Some((store, instance));
        }
        let (store, plugin) = l.instance.as_mut().expect("made above");
        store.set_epoch_deadline(ticks);
        store.data_mut().limits.hit = false;
        let result = f(plugin, store);
        // A call that found its memory full is an error even if the
        // plugin coped (a component's allocator usually aborts, but one
        // may return something partial), and the instance is replaced:
        // it's at its limit, so the next call would fail too.
        let hit = store.data().limits.hit;
        match result {
            Ok(v) if !hit => Ok(v),
            Ok(_) => {
                let e = self.failure(store, wasmtime::Error::msg("out of memory"));
                l.instance = None;
                Err(e)
            }
            Err(e) => {
                // Never reuse an instance that trapped (D-043).
                let e = self.failure(store, e);
                l.instance = None;
                Err(e)
            }
        }
    }

    /// Why a call failed, as the plugin's errors say it: running out of
    /// memory is named, since its trap (`unreachable`, from the guest's
    /// allocator) says nothing of it.
    fn failure(&self, store: &Store<State>, e: wasmtime::Error) -> String {
        if store.data().limits.hit {
            let limit = match self.memory_limit {
                b if b >= 1 << 20 => format!("{} MB", b >> 20),
                b => format!("{} KB", b >> 10),
            };
            format!("it used more than its {limit} of memory and was stopped")
        } else {
            format!("{e:#}")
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
    /// Whether the component exports the world `actions` (1.4).
    pub fn has_actions(&self) -> bool {
        *self.has_actions.get_or_init(|| {
            self.linked()
                .and_then(|p| ActionsPre::new(p).map_err(|e| format!("{e:#}")))
                .is_ok()
        })
    }

    /// `action`'s presentation for `event`: through the world `actions`;
    /// enabled and shown for a component without it.
    pub fn update_action(&self, action: &str, event: &ActionEvent) -> Result<Presentation, String> {
        if !self.has_actions() {
            return Ok(Presentation {
                enabled: true,
                visible: true,
                title: None,
            });
        }
        self.call_in(
            &self.actions_world,
            UPDATE_TICKS,
            |pre| ActionsPre::new(pre).map_err(|e| format!("{e:#}")),
            |pre, store| pre.instantiate(store),
            |a, s| a.call_update_action(s, action, event),
        )
    }

    /// Run `action` for `event`: through the world `actions`, else
    /// `plugin`'s `run-action` on the editor's file and primary caret.
    pub fn perform_action(
        &self,
        action: &str,
        event: &ActionEvent,
    ) -> Result<ActionOutcome, String> {
        if self.has_actions() {
            return self.call_in(
                &self.actions_world,
                ACTION_TICKS,
                |pre| ActionsPre::new(pre).map_err(|e| format!("{e:#}")),
                |pre, store| pre.instantiate(store),
                |a, s| a.call_perform_action(s, action, event),
            )?;
        }
        let Some(GivenFile {
            path,
            text: Some(text),
        }) = &event.file
        else {
            return Err("it needs a file open in the editor".into());
        };
        let caret = event.carets.first().copied().unwrap_or(Caret {
            offset: 0,
            start: 0,
            end: 0,
        });
        let r = self.run_action(
            action,
            &ActionContext {
                path: path.clone(),
                text: text.clone(),
                selection_start: caret.start,
                selection_end: caret.end,
            },
        )?;
        Ok(ActionOutcome {
            edits: vec![FileEdit {
                path: path.clone(),
                edits: r.edits,
            }],
            created: Vec::new(),
            carets: None,
            message: r.message,
        })
    }

    /// Run the inspection `inspection` on `context`: through the world
    /// `inspector` if the component exports it (findings with fixes),
    /// else `plugin`'s `inspect` (findings without).
    pub fn inspect_file(
        &self,
        inspection: &str,
        context: &InspectContext,
    ) -> Result<Vec<Finding>, String> {
        let has = *self.has_inspector.get_or_init(|| {
            self.linked()
                .and_then(|p| InspectorPre::new(p).map_err(|e| format!("{e:#}")))
                .is_ok()
        });
        if !has {
            let found = self.inspect(
                inspection,
                std::path::Path::new(&context.path),
                &context.text,
            )?;
            return Ok(found
                .into_iter()
                .map(|p| Finding {
                    start: p.start,
                    end: p.end,
                    message: p.message,
                    fixes: Vec::new(),
                })
                .collect());
        }
        self.call_in(
            &self.inspector_world,
            INSPECT_TICKS,
            |pre| InspectorPre::new(pre).map_err(|e| format!("{e:#}")),
            |pre, store| pre.instantiate(store),
            |i, s| i.call_inspect_file(s, inspection, context),
        )
    }

    /// Run the annotator `annotator` through the world `annotator`.
    pub fn annotate(
        &self,
        annotator: &str,
        context: &AnnotateContext,
    ) -> Result<Vec<Annotation>, String> {
        self.call_in(
            &self.annotator_world,
            ANNOTATE_TICKS,
            |pre| AnnotatorPre::new(pre).map_err(|e| format!("{e:#}")),
            |pre, store| pre.instantiate(store),
            |a, s| a.call_annotate(s, annotator, context),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `host.plugin-active` answers from the plugins loaded with it.
    #[test]
    fn plugin_active_answers_from_the_loaded_plugins() {
        use oxide::plugin::host::Host;
        let mut state = State {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            limits: Limits {
                memory: MEMORY_LIMIT,
                hit: false,
            },
            plugin: "me".into(),
            active: Arc::new(["zig".to_string()].into()),
        };
        assert!(state.plugin_active("zig".into()));
        assert!(!state.plugin_active("gone".into()));
    }

    /// An instance can't grow past its memory limit: the call that needed
    /// more fails saying so, and the next one gets a fresh instance and
    /// works. The Text Tools example, its limit lowered to 8 MB, is
    /// handed a 16 MB text (copied into its memory to be called with).
    #[test]
    fn an_instance_is_held_to_its_memory_limit() {
        let bytes = ComponentBytes::read(Path::new("../../plugins/text-tools/text_tools.wasm"));
        let code = Code::new("text-tools", bytes, None).with_memory_limit(8 << 20);
        let small = "// TODO: one\n";
        let found = code.inspect("todo", Path::new("a.rs"), small);
        assert_eq!(found.map(|p| p.len()), Ok(1), "it fits");
        let big = "x".repeat(16 << 20);
        let e = code
            .inspect("todo", Path::new("a.rs"), &big)
            .expect_err("too big for 8 MB");
        assert_eq!(e, "it used more than its 8 MB of memory and was stopped");
        let found = code.inspect("todo", Path::new("a.rs"), small);
        assert_eq!(found.map(|p| p.len()), Ok(1), "a fresh instance");
        // An instance whose first memory is over the limit can't start.
        let bytes = ComponentBytes::read(Path::new("../../plugins/text-tools/text_tools.wasm"));
        let tiny = Code::new("text-tools", bytes, None).with_memory_limit(1 << 10);
        assert_eq!(
            tiny.inspect("todo", Path::new("a.rs"), small)
                .map(|p| p.len()),
            Err("it used more than its 1 KB of memory and was stopped".into())
        );
    }
}
