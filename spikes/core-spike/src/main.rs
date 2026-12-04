//! Phase 0 core spike: the threading and incremental-computation model
//! (PLAN §2.1), using salsa over a generated 1M-line workspace.
//!
//! The model is rust-analyzer's:
//! - `AnalysisHost` owns the one mutable database. It lives on the main
//!   thread and is the only thing that applies edits.
//! - `Analysis` is a cheap snapshot (a database clone) that any thread can
//!   query. Every query returns `Cancellable<T>`.
//! - Applying an edit cancels all outstanding snapshots: their queries
//!   unwind with `Cancelled` at the next query boundary, and the edit
//!   proceeds once they've dropped. The edit therefore blocks the main
//!   thread for exactly as long as cancellation takes, which is what we
//!   measure.
//!
//! ```text
//! core-spike [--files N]     (default 2000 files ≈ 1.1M lines)
//! ```

use core_spike::{corpus, db};

use std::panic::AssertUnwindSafe;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use salsa::{Cancelled, Setter};

use db::{Db, RootDatabase, SourceFile, diagnostics, workspace_diagnostic_count};

type Cancellable<T> = Result<T, Cancelled>;

/// Owns the mutable database. Main thread only.
struct AnalysisHost {
    db: RootDatabase,
}

/// A read-only snapshot, safe to send to another thread.
#[derive(Clone)]
struct Analysis {
    db: RootDatabase,
}

impl AnalysisHost {
    fn snapshot(&self) -> Analysis {
        Analysis {
            db: self.db.clone(),
        }
    }

    /// Replace a file's text. Cancels every snapshot and blocks until they
    /// have all been dropped.
    fn set_file_text(&mut self, file: SourceFile, text: String) {
        file.set_text(&mut self.db).to(text);
    }

    fn file(&self, i: usize) -> SourceFile {
        self.db.workspace().files(&self.db)[i]
    }
}

impl Analysis {
    fn diagnostics(&self, file: SourceFile) -> Cancellable<usize> {
        Cancelled::catch(AssertUnwindSafe(|| diagnostics(&self.db, file).len()))
    }

    /// Whole-workspace diagnostics, in parallel. Each rayon task works on
    /// its own clone, so cancellation reaches every thread.
    ///
    /// Cancellation is caught *per item* and turned into an `Err`, so
    /// rayon's `try_reduce` stops scheduling the remaining items. Letting
    /// the `Cancelled` panic escape instead makes rayon run every remaining
    /// item (each of which then panics too): ~2000 panics, ~12 ms of the
    /// main thread blocked per edit (decisions.md D-032).
    fn workspace_diagnostics_par(&self) -> Cancellable<usize> {
        let files = self.db.workspace().files(&self.db).clone();
        // Databases are Send but not Sync: hand each rayon worker its own
        // clone through a Mutex.
        let base = std::sync::Mutex::new(self.db.clone());
        files
            .par_iter()
            .map_init(
                || base.lock().unwrap().clone(),
                |db, &f| {
                    Cancelled::catch(AssertUnwindSafe(|| {
                        use salsa::Database;
                        db.unwind_if_revision_cancelled();
                        diagnostics(db, f).len()
                    }))
                },
            )
            .try_reduce(|| 0, |a, b| Ok(a + b))
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok();
    out.and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

fn percentiles(mut v: Vec<f64>) -> (f64, f64, f64) {
    v.sort_by(f64::total_cmp);
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (p(0.5), p(0.99), *v.last().unwrap())
}

fn counts_line(c: [usize; 5]) -> String {
    format!(
        "executed: parse {} · file_symbols {} · symbol_index {} · resolve {} · diagnostics {}",
        c[0], c[1], c[2], c[3], c[4]
    )
}

/// Insert a statement line into function 3 of `text` (a body-only edit).
fn edit_body(text: &str, n: usize) -> String {
    let marker = "pub fn f0_3(";
    let at = text.find(marker).expect("f0_3 exists");
    let body = at + text[at..].find('\n').unwrap() + 1;
    let mut s = text.to_string();
    s.insert_str(body, &format!("    let typed_{n} = f0_1(input, {n});\n"));
    s
}

fn main() {
    let mut files = 2000;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--files" {
            files = args.next().and_then(|v| v.parse().ok()).unwrap_or(files);
        }
    }

    let t = Instant::now();
    let corpus = corpus::generate(files);
    let lines: usize = corpus.iter().map(|(_, t)| t.lines().count()).sum();
    let bytes: usize = corpus.iter().map(|(_, t)| t.len()).sum();
    println!("== core-spike ==");
    println!(
        "corpus: {files} files, {lines} lines, {:.1} MB, generated in {:.0} ms | {} threads",
        bytes as f64 / 1e6,
        ms(t.elapsed()),
        rayon::current_num_threads()
    );

    // 1. Cold, single-threaded.
    let mut host = AnalysisHost {
        db: RootDatabase::new(corpus.clone()),
    };
    let rss_before = rss_mb();
    let t = Instant::now();
    let total = workspace_diagnostic_count(&host.db);
    println!(
        "cold, 1 thread:         {:>8.1} ms  ({total} diagnostics) {}",
        ms(t.elapsed()),
        counts_line(host.db.counts.take())
    );
    println!(
        "memory: {:.0} MB RSS after full analysis (+{:.0} MB for analysis results)",
        rss_mb(),
        rss_mb() - rss_before
    );

    // 2. Warm: nothing changed, everything is a cache hit.
    let t = Instant::now();
    workspace_diagnostic_count(&host.db);
    println!(
        "warm, no change:        {:>8.2} ms  {}",
        ms(t.elapsed()),
        counts_line(host.db.counts.take())
    );

    // 3. Cold, parallel (fresh database).
    {
        let fresh = AnalysisHost {
            db: RootDatabase::new(corpus.clone()),
        };
        let t = Instant::now();
        let n = fresh.snapshot().workspace_diagnostics_par().unwrap();
        println!(
            "cold, parallel:         {:>8.1} ms  ({n} diagnostics)",
            ms(t.elapsed())
        );
    }

    // 4. Body edit in file 0: symbols unchanged.
    let f0 = host.file(0);
    let text0 = f0.text(&host.db).clone();
    let t = Instant::now();
    host.set_file_text(f0, edit_body(&text0, 0));
    let set = t.elapsed();
    let t = Instant::now();
    let here = host.snapshot().diagnostics(f0).unwrap();
    let current = t.elapsed();
    let t = Instant::now();
    workspace_diagnostic_count(&host.db);
    println!(
        "body edit: set {:.3} ms · current file diagnostics {:.3} ms ({here}) · whole workspace {:.2} ms\n    {}",
        ms(set),
        ms(current),
        ms(t.elapsed()),
        counts_line(host.db.counts.take())
    );

    // 5. Rename f0_0: index changes; only callers of f0_0 recompute.
    let text0 = f0.text(&host.db).clone();
    let callers = corpus.iter().filter(|(_, t)| t.contains("f0_0(")).count();
    let t = Instant::now();
    host.set_file_text(f0, text0.replace("pub fn f0_0(", "pub fn f0_0_renamed("));
    let set = t.elapsed();
    let t = Instant::now();
    let n = workspace_diagnostic_count(&host.db);
    println!(
        "rename f0_0 ({callers} files call it): set {:.3} ms · whole workspace {:.1} ms ({n} diagnostics)\n    {}",
        ms(set),
        ms(t.elapsed()),
        counts_line(host.db.counts.take())
    );
    host.set_file_text(f0, text0);
    workspace_diagnostic_count(&host.db);
    host.db.counts.take();

    // 6. Typing at 120 Hz while a background worker keeps recomputing
    //    workspace diagnostics on the latest snapshot. Measures how long each
    //    edit blocks the main thread (cancellation latency) and how fresh
    //    results are.
    for mode in [
        WorkerMode::None,
        WorkerMode::Sequential,
        WorkerMode::Parallel,
    ] {
        typing_simulation(&mut host, mode);
    }

    // 7. Durability: how much of the per-edit revalidation sweep disappears
    //    when most files are high-durability libraries?
    durability_comparison(&corpus);
}

/// Edit a function body in a workspace file, then re-query (a) diagnostics
/// for every file and (b) only library-file data, with 0% vs 95% of files
/// marked as high-durability libraries.
fn durability_comparison(corpus: &[(String, String)]) {
    use core_spike::db::parse;
    println!("durability (body edit in a workspace file, then re-query):");
    for library_pct in [0usize, 95] {
        let library_from = corpus.len() * (100 - library_pct) / 100;
        let mut host = AnalysisHost {
            db: RootDatabase::with_libraries(corpus.to_vec(), library_from),
        };
        workspace_diagnostic_count(&host.db);
        let files = host.db.workspace().files(&host.db).clone();
        let mut sweep = Vec::new();
        let mut lib_parse = Vec::new();
        // The same 95% of files in both runs, so the comparison is fair.
        let lib_files = &files[corpus.len() * 5 / 100..];
        let f0 = host.file(0);
        let mut text = f0.text(&host.db).clone();
        for n in 0..20 {
            text = edit_body(&text, 1000 + n);
            host.set_file_text(f0, text.clone());
            // (a) Diagnostics depend on the global index, which includes
            // workspace files, so they stay low-durability.
            host.db.counts.take();
            let t = Instant::now();
            for &f in &files[..corpus.len() * 5 / 100] {
                diagnostics(&host.db, f);
            }
            let ws_part = ms(t.elapsed());
            let t2 = Instant::now();
            for &f in &files[corpus.len() * 5 / 100..] {
                diagnostics(&host.db, f);
            }
            let lib_part = ms(t2.elapsed());
            sweep.push(ws_part + lib_part);
            if n == 19 {
                println!(
                    "    [{library_pct}% HIGH] first 5% of files {ws_part:.2} ms, other 95% {lib_part:.2} ms; {}",
                    counts_line(host.db.counts.take())
                );
            }
            // (b) Library-only data: every library file's parse.
            let t = Instant::now();
            for &f in lib_files {
                parse(&host.db, f);
            }
            lib_parse.push(ms(t.elapsed()));
        }
        let (s50, _, _) = percentiles(sweep);
        let (l50, _, _) = percentiles(lib_parse);
        println!(
            "    {library_pct:>2}% marked HIGH: whole-workspace diagnostics sweep p50 {s50:.2} ms · re-query {} untouched files' parses p50 {l50:.3} ms",
            lib_files.len()
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum WorkerMode {
    None,
    Sequential,
    Parallel,
}

fn typing_simulation(host: &mut AnalysisHost, mode: WorkerMode) {
    // Make the worker's job expensive: invalidate every file's diagnostics by
    // touching the index (rename + rename back) before each burst.
    let (snap_tx, snap_rx) = mpsc::channel::<(usize, Analysis)>();
    let (done_tx, done_rx) = mpsc::channel::<(usize, Cancellable<usize>, Instant)>();
    let worker = thread::spawn(move || {
        while let Ok((version, snap)) = snap_rx.recv() {
            // Skip to the newest snapshot if several queued up.
            let (version, snap) = snap_rx.try_iter().last().unwrap_or((version, snap));
            let result = match mode {
                WorkerMode::None => Ok(0),
                WorkerMode::Sequential => {
                    Cancelled::catch(AssertUnwindSafe(|| workspace_diagnostic_count(&snap.db)))
                }
                WorkerMode::Parallel => snap.workspace_diagnostics_par(),
            };
            drop(snap);
            let _ = done_tx.send((version, result, Instant::now()));
        }
    });

    let f0 = host.file(0);
    let f1 = host.file(1);
    let base0 = f0.text(&host.db).clone();
    let base1 = f1.text(&host.db).clone();
    let mut blocked = Vec::new();
    let mut current = Vec::new();
    let edits = 240; // 2 s at 120 Hz
    let frame = Duration::from_micros(8333);

    // Start from a state where the worker has real work: change a symbol in
    // file 1 so every `resolve` and many diagnostics recompute.
    host.set_file_text(f1, base1.replace("pub fn f1_0(", "pub fn f1_0_x("));
    if mode != WorkerMode::None {
        snap_tx.send((0, host.snapshot())).unwrap();
    }
    thread::sleep(Duration::from_millis(3));

    let mut text = base0.clone();
    let start = Instant::now();
    for n in 1..=edits {
        let tick = start + frame * n as u32;
        if let Some(wait) = tick.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
        text = edit_body(&text, n);
        // Every 30th keystroke also renames a symbol, so the worker always
        // has whole-workspace work to cancel.
        let t = Instant::now();
        if n % 30 == 0 {
            host.set_file_text(
                f1,
                base1.replace("pub fn f1_0(", &format!("pub fn f1_0_{n}(")),
            );
        }
        host.set_file_text(f0, text.clone());
        blocked.push(ms(t.elapsed()));

        // What the editor needs right away: diagnostics for the open file.
        let t = Instant::now();
        host.snapshot().diagnostics(f0).unwrap();
        current.push(ms(t.elapsed()));

        if mode != WorkerMode::None {
            snap_tx.send((n, host.snapshot())).unwrap();
        }
    }
    let typing_end = Instant::now();
    drop(snap_tx);
    let mut completed = 0;
    let mut cancelled = 0;
    let mut last_done = None;
    for (version, result, at) in done_rx.iter() {
        match result {
            Ok(_) => {
                completed += 1;
                if version == edits {
                    last_done = Some(at);
                }
            }
            Err(_) => cancelled += 1,
        }
    }
    worker.join().unwrap();

    let (b50, b99, bmax) = percentiles(blocked);
    let (c50, c99, cmax) = percentiles(current);
    println!("typing at 120 Hz for 2 s ({edits} edits), background worker: {mode:?}");
    println!(
        "    main thread blocked per edit (cancellation): p50 {b50:.3} p99 {b99:.3} max {bmax:.3} ms"
    );
    println!(
        "    open-file diagnostics after edit:           p50 {c50:.3} p99 {c99:.3} max {cmax:.3} ms"
    );
    println!("    worker runs: {completed} completed, {cancelled} cancelled");
    if let Some(at) = last_done {
        println!(
            "    whole-workspace diagnostics fresh {:.1} ms after the last keystroke",
            ms(at - typing_end)
        );
    }
    host.set_file_text(f0, base0);
    host.set_file_text(f1, base1);
}
