//! rust-analyzer in-process (ADR 0004): load a real Cargo workspace through
//! the `ra_ap_*` crates and measure what an editor needs.
//!
//! ```text
//! ra-spike [WORKSPACE_DIR] [FILE_IN_IT] [COMPLETE_AFTER]
//! ```
//! Defaults to this repository, `crates/oxide-editor/src/lib.rs` and
//! completing after `self.` (in the first `self.buffer.`). `COMPLETE_AFTER`
//! is text in the file: completion is requested right after its first
//! occurrence. E.g. `fixtures/axum-service src/routes/todos.rs "state."`.
//! Measures: workspace load (cargo metadata, sysroot, VFS), cache priming,
//! diagnostics (cold, warm), completion after `self.`, an edit followed by
//! diagnostics and completion (what typing costs), and resident memory.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ra_ap_ide::{
    AnalysisHost, AssistResolveStrategy, CallableSnippets, CompletionConfig,
    CompletionFieldsToResolve, DiagnosticsConfig, FileId, FilePosition, RaFixtureConfig, TextSize,
};
use ra_ap_ide_db::ChangeWithProcMacros;
use ra_ap_ide_db::imports::insert_use::{ImportGranularity, InsertUseConfig, PrefixKind};
use ra_ap_load_cargo::{LoadCargoConfig, ProcMacroServerChoice, load_workspace_at};
use ra_ap_paths::AbsPathBuf;
use ra_ap_project_model::{CargoConfig, RustLibSource};
use ra_ap_vfs::VfsPath;

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    out.ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn completion_config() -> CompletionConfig<'static> {
    CompletionConfig {
        enable_postfix_completions: true,
        enable_imports_on_the_fly: true,
        enable_self_on_the_fly: true,
        enable_auto_iter: true,
        enable_auto_await: true,
        enable_private_editable: false,
        enable_term_search: false,
        enable_turbofish: true,
        term_search_fuel: 200,
        full_function_signatures: false,
        callable: Some(CallableSnippets::FillArguments),
        add_colons_to_module: true,
        add_semicolon_to_unit: true,
        snippet_cap: ra_ap_ide_db::SnippetCap::new(true),
        insert_use: InsertUseConfig {
            granularity: ImportGranularity::Crate,
            enforce_granularity: true,
            prefix_kind: PrefixKind::Plain,
            group: true,
            skip_glob_imports: true,
        },
        prefer_no_std: false,
        prefer_prelude: true,
        prefer_absolute: false,
        snippets: Vec::new(),
        limit: None,
        fields_to_resolve: CompletionFieldsToResolve::empty(),
        exclude_flyimport: Vec::new(),
        exclude_traits: &[],
        ra_fixture: RaFixtureConfig::default(),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let file_rel = args
        .next()
        .unwrap_or_else(|| "crates/oxide-editor/src/lib.rs".into());
    let anchor = args.next();
    println!("== ra-spike: rust-analyzer 0.0.358 in-process ==");
    println!("rss at start: {:.0} MB", rss_mb());

    // ── Load ────────────────────────────────────────────────────────────
    let cargo_config = CargoConfig {
        sysroot: Some(RustLibSource::Discover),
        ..Default::default()
    };
    let load_config = LoadCargoConfig {
        // No `cargo check` for build-script outputs: that's a full build.
        load_out_dirs_from_check: false,
        // Proc macros run in the toolchain's proc-macro server (a separate
        // process, as in rust-analyzer itself).
        with_proc_macro_server: ProcMacroServerChoice::Sysroot,
        prefill_caches: false,
        num_worker_threads: std::thread::available_parallelism().map_or(4, |n| n.get()),
        proc_macro_processes: 1,
    };
    let t = Instant::now();
    let verbose = std::env::var_os("RA_SPIKE_VERBOSE").is_some();
    let progress = move |msg: String| {
        if verbose {
            eprintln!("  [load {:.1} s] {msg}", t.elapsed().as_secs_f32());
        }
    };
    let (db, vfs, proc_macro) =
        load_workspace_at(&root, &cargo_config, &load_config, &progress).expect("load workspace");
    let load_ms = ms(t);
    let files = vfs.iter().count();
    println!(
        "load: {load_ms:.0} ms ({files} files in the VFS, proc-macro server: {}) · rss {:.0} MB",
        if proc_macro.is_some() { "yes" } else { "no" },
        rss_mb()
    );

    let abs = AbsPathBuf::assert_utf8(
        std::fs::canonicalize(Path::new(&root).join(&file_rel)).expect("file exists"),
    );
    let (file_id, _) = vfs
        .file_id(&VfsPath::from(abs))
        .expect("file is in the workspace");
    let mut host = AnalysisHost::with_database(db);

    // ── Priming (what "indexing" costs) ─────────────────────────────────
    let t = Instant::now();
    let analysis = host.analysis();
    // The scope must be closed under dependencies; an empty one primes
    // nothing. Everything, as rust-analyzer does at startup.
    // RA_SPIKE_NO_PRIME=1: skip priming; queries compute on demand.
    let no_prime = std::env::var_os("RA_SPIKE_NO_PRIME").is_some();
    let crates = if no_prime {
        std::sync::Arc::from(Vec::new())
    } else {
        ra_ap_ide_db::base_db::all_crates(host.raw_database())
    };
    let threads = load_config.num_worker_threads;
    let _ = analysis.parallel_prime_caches(&crates, threads, |p| {
        if verbose {
            eprintln!(
                "  [prime {:.1} s] {}/{} crates",
                t.elapsed().as_secs_f32(),
                p.crates_done,
                p.crates_total
            );
        }
    });
    // A live snapshot blocks every write: `apply_change` waits until all
    // `Analysis` values are dropped (salsa's cancel-then-wait). Holding
    // this one deadlocked the first edit.
    drop(analysis);
    println!(
        "prime caches ({} crates, {threads} threads): {:.0} ms · rss {:.0} MB",
        crates.len(),
        ms(t),
        rss_mb()
    );

    // ── Diagnostics ─────────────────────────────────────────────────────
    // rust-analyzer's defaults: experimental diagnostics off
    // (`rust-analyzer.diagnostics.experimental.enable = false`). The test
    // sample turns them on, and they report false errors on axum handlers
    // (D-064). RA_SPIKE_EXPERIMENTAL=1 turns them back on.
    let diag_config = DiagnosticsConfig {
        disable_experimental: std::env::var_os("RA_SPIKE_EXPERIMENTAL").is_none(),
        ..DiagnosticsConfig::test_sample()
    };
    let diagnostics = |host: &AnalysisHost, file_id: FileId| {
        let a = host.analysis();
        let t = Instant::now();
        let d = a
            .full_diagnostics(&diag_config, AssistResolveStrategy::None, file_id)
            .expect("not cancelled");
        (ms(t), d.len())
    };
    let (cold, n) = diagnostics(&host, file_id);
    if std::env::var_os("RA_SPIKE_VERBOSE").is_some() {
        let a = host.analysis();
        for d in a
            .full_diagnostics(&diag_config, AssistResolveStrategy::None, file_id)
            .unwrap()
        {
            eprintln!("  diagnostic {:?}: {}", d.code, d.message);
        }
    }
    let (warm, _) = diagnostics(&host, file_id);
    let lines = host
        .analysis()
        .file_text(file_id)
        .map_or(0, |t| t.lines().count());
    println!(
        "diagnostics for {file_rel} ({lines} lines): cold {cold:.1} ms, warm {warm:.2} ms ({n} found)"
    );

    // ── Completion after `self.` ────────────────────────────────────────
    let text = host.analysis().file_text(file_id).unwrap().to_string();
    let at = match &anchor {
        Some(a) => {
            text.find(a.as_str())
                .expect("COMPLETE_AFTER occurs in the file")
                + a.len()
        }
        None => {
            text.find("self.buffer.")
                .expect("a `self.buffer.` in the file")
                + "self.".len()
        }
    };
    let what = anchor.clone().unwrap_or_else(|| "self.".into());
    let completion = |host: &AnalysisHost, file_id: FileId, offset: usize| {
        let a = host.analysis();
        let config = completion_config();
        let t = Instant::now();
        let items = a
            .completions(
                &config,
                FilePosition {
                    file_id,
                    offset: TextSize::from(offset as u32),
                },
                Some('.'),
            )
            .expect("not cancelled")
            .unwrap_or_default();
        (ms(t), items)
    };
    let (cold, items) = completion(&host, file_id, at);
    let (warm, _) = completion(&host, file_id, at);
    // rust-analyzer returns items unsorted; clients sort by relevance.
    let mut ranked: Vec<_> = items.iter().collect();
    ranked.sort_by_key(|i| std::cmp::Reverse(i.relevance.score()));
    let sample: Vec<String> = ranked
        .iter()
        .take(6)
        .map(|i| i.label.primary.to_string())
        .collect();
    println!(
        "completion after `{what}`: cold {cold:.1} ms, warm {warm:.2} ms ({} items: {}…)",
        items.len(),
        sample.join(", ")
    );

    // ── Typing: edit, then diagnostics and completion ───────────────────
    // Append a function with a type error, then type into it a few times.
    let mut edited = text.clone();
    edited.push_str("\nfn __ra_spike() -> u32 { let s: &str = 1; 0 }\n");
    let mut timings = Vec::new();
    for i in 0..5 {
        edited.push_str(&format!("// keystroke {i}\n"));
        let mut change = ChangeWithProcMacros::default();
        change.change_file(file_id, Some(edited.clone()));
        let t = Instant::now();
        host.apply_change(change);
        let apply = ms(t);
        let (d_ms, n) = diagnostics(&host, file_id);
        let (c_ms, _) = completion(&host, file_id, at);
        timings.push((apply, d_ms, c_ms, n));
    }
    for (i, (apply, d, c, n)) in timings.iter().enumerate() {
        println!(
            "edit {i}: apply {apply:.2} ms · diagnostics {d:.1} ms ({n} found) · completion {c:.1} ms"
        );
    }
    // ── Coexistence: our salsa database next to rust-analyzer's ─────────
    // Both use salsa 0.28 (one crate in the build). Run a core-spike query
    // while rust-analyzer's database and a snapshot of it are alive.
    {
        use core_spike::db::{Db, RootDatabase as CoreDb, diagnostics as core_diagnostics};
        let snapshot = host.analysis();
        let t = Instant::now();
        let core = CoreDb::new(core_spike::corpus::generate(50));
        let file = core.workspace().files(&core)[0];
        let n = core_diagnostics(&core, file).len();
        let (ra_ms, _) = {
            let t = Instant::now();
            let d = snapshot
                .full_diagnostics(&diag_config, AssistResolveStrategy::None, file_id)
                .expect("not cancelled");
            (ms(t), d.len())
        };
        println!(
            "coexistence: core-spike query {:.1} ms ({n} diagnostics) with rust-analyzer live; rust-analyzer query after it {ra_ms:.2} ms",
            ms(t) - ra_ms
        );
    }
    println!("rss at end: {:.0} MB", rss_mb());
}
