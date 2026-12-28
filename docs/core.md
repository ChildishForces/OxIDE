# Threading and incremental computation (Phase 0)

This document explains `spikes/core-spike`: how OxIDE will compute derived data (parse trees, symbols, resolution, diagnostics) incrementally and concurrently without blocking typing. The decisions are D-029 to D-034, collated in [`contributing/core-language-servers.md`](contributing/core-language-servers.md).

---

## 1. The problem

IntelliJ protects its model with a global read/write lock:
- background readers hold read actions;
- an edit needs the write lock, so it must wait for readers to reach a checkpoint;
- caches are invalidated coarsely, by modification counters.

That works, but it's the source of many "UI freeze" bugs, and it recomputes more than necessary.

OxIDE uses **salsa** (D-029), the incremental engine under rust-analyzer, and rust-analyzer's **snapshot + cancellation** threading model (D-030).

## 2. Salsa in one page

| Concept | In the spike | Meaning |
|---|---|---|
| Input | `SourceFile { path, text }`, `Workspace { files }` | Set from outside (`file.set_text(&mut db).to(..)`). Setting one starts a new *revision*. |
| Interned | `Name { text }` | A deduplicated value with a cheap ID, so queries can be keyed by it (`resolve(name)`). |
| Tracked function | `parse`, `file_symbols`, `symbol_index`, `resolve`, `diagnostics` | Memoized. salsa records which inputs and queries each one read. |

**Re-running after an edit.** In a new revision, asking for a memoized query first *verifies* it: has anything it read changed? If not, the memo is reused. If so, the query re-runs. If the re-run produces a value **equal** to the old one, the memo is *backdated*: dependents see "unchanged" and don't re-run either. Backdating is what makes this efficient.

The spike's query graph:

```text
SourceFile.text ──► parse(file) ──► file_symbols(file) ─┐
                         │                              ├─► symbol_index(ws) ──► resolve(name) ─┐
Workspace.files ─────────┼──────────────────────────────┘                                       │
                         └──────────────────────────────────────────────────────────────────────┴─► diagnostics(file)
```

### 2.1 What an edit recomputes

| Edit | Re-executes | Why the rest is skipped |
|---|---|---|
| Change a function body | `parse(f)`, `file_symbols(f)` (same value, so backdated), `diagnostics(f)` | `file_symbols` didn't change, so `symbol_index`, every `resolve` and other files' diagnostics are reused |
| Rename a function | the above, plus `symbol_index` and every `resolve` (cheap); then `diagnostics` only for files calling a name whose resolution **changed** (19 of 2,000) | `resolve(name)` backdates for every unaffected name |

### 2.2 The rule this taught us (D-031)

The first version stored line numbers in `file_symbols`. Every edit then shifted positions, the index changed, and everything downstream re-ran. **Data with many dependents must not contain positions.** Definitions are `(file, item index)`, and lines are computed on demand from the per-file parse. The real PSI and stub design must follow the same rule: stable item IDs, with offsets resolved lazily.

---

## 3. Snapshots and cancellation

```rust
struct AnalysisHost { db: RootDatabase }   // the only &mut; applies edits
struct Analysis     { db: RootDatabase }   // a clone; Send; every query → Cancellable<T>
```

- `host.snapshot()` clones the database. The clones share storage, so this is cheap.
- A snapshot can be sent to another thread and queried.
- **Applying an edit** (`set_text` on the host):
  1. sets the cancellation flag;
  2. every snapshot's running query unwinds with `salsa::Cancelled` the next time it fetches or verifies a query, or calls `db.unwind_if_revision_cancelled()`;
  3. the snapshots get dropped;
  4. the edit **waits until it is the only clone left**, then bumps the revision.
- `Cancelled::catch(|| ...)` turns that unwind into `Err(Cancelled)`.

The time an edit blocks therefore equals how quickly every snapshot notices cancellation. Two rules keep that small (D-032):

1. **Long loops that don't call queries must check for cancellation themselves.** `symbol_index` calls `db.unwind_if_revision_cancelled()` once per file.
2. **Never let `Cancelled` escape a rayon parallel iterator.** Catch it per item and use a short-circuiting combinator (`try_reduce`). Otherwise rayon runs every remaining item, and each one panics too. With 2,000 files that blocked each edit for 11.7 ms; with the fix it is 0.19 ms (p50). See `Analysis::workspace_diagnostics_par`.

Databases are `Send` but not `Sync`. To give each rayon worker its own clone, wrap the snapshot in a `Mutex` and clone inside `map_init`.

---

## 4. Where things run (D-033)

The typing simulation measured what an edit costs the thread that applies it:

| | p50 | p99 |
|---|---|---|
| Blocking from cancellation and revision bookkeeping | 0.02–0.2 ms | 1.3–2.2 ms |
| Open-file diagnostics after a symbol-changing edit, if computed on that thread | — | 10–15 ms |

Both are too much for the UI thread at 120 Hz (8.3 ms per frame), so OxIDE uses three tiers:

```text
 UI thread                    Analysis thread                 Worker pool (rayon)
 ─────────                    ───────────────                 ───────────────────
 rope buffers                 AnalysisHost (salsa db)          queries on snapshots
 keystroke → rope edit  ───►  coalesce edits, apply ─────►    1. open file: highlight, diagnostics
 repaint immediately          host.snapshot() ──────────►     2. workspace-wide work
 apply results if current ◄── results tagged with revision ◄──
```

- Typing never waits on analysis. Results arrive asynchronously, tagged with the revision they were computed for, and results for an old revision are dropped.
- **Freshness, measured:** the open file's diagnostics are ready about 0.2 ms after an edit is applied (p50). Whole-workspace diagnostics are fresh about 18 ms after the last keystroke.

---

## 5. Numbers

See "Spike 3 results" in [`contributing/performance-verification.md`](contributing/performance-verification.md). Headlines for a 1.3M-line workspace:

| Measure | Result |
|---|---|
| Cold analysis | 87 ms with 16 threads |
| Re-query with nothing changed | 0.02 ms |
| Body edit → open file's diagnostics | 0.28 ms |
| Memoized results | +78 MB |

**Revalidation (D-034, D-041, D-042).** After any edit, salsa must re-check memos from earlier revisions.
- **Durability:** library inputs are `Durability::HIGH`. Queries that depend *only* on high-durability inputs skip the re-check entirely, and that "only" is strict: one read of a low-durability field anywhere in the chain disables it. With 95% of files as libraries, the full sweep fell from 10 ms to 1.3 ms.
- **Immortal interning:** interned identifiers are never collected (`revisions = usize::MAX`), which avoids a low-durability dependency on every name read.

## 5.1 rust-analyzer in the same process (D-063)

rust-analyzer's `ra_ap_*` crates (0.0.358) use the **same salsa (0.28)** as our core, so in the spike the build had one salsa crate and both databases lived in one process: a core-spike query ran in 4.7 ms next to a live rust-analyzer database and snapshot (`ra-spike`, since removed; it's in git history at `b3fcb7ed`). The same snapshot rule applies: **a write (`AnalysisHost::apply_change`) waits for every outstanding `Analysis` snapshot to be dropped**, so a snapshot held across an edit deadlocks. On this repo (450 crates): load 0.6–0.7 s, priming 3.1 s, diagnostics ~1 ms warm and 5–10 ms after an edit, completion 6–14 ms, and 3.5 GB resident (see D-063).

## 5.2 Language servers: `oxide-lsp` (D-068)

rust-analyzer runs out of process (D-065). `oxide-lsp::LspClient` keeps the UI thread free:
- **Threads:** a writer thread owns the server's stdin and a reader thread parses its stdout. Client calls only queue a message (`did_change`, `completion`, `pull_diagnostics`, `cancel`) and return, with request ids where there's an answer to come.
- **Events:** answers, diagnostics, progress and status arrive as `LspEvent`s. The reader calls a wake callback (the host's `Waker`), and the UI thread drains them in `wake`. Server-to-client requests (`workspace/configuration`, progress tokens, `workspace/diagnostic/refresh`) are answered on the reader thread.
- **Sync:** `oxide_text::Buffer::track_changes` records every edit (including undo and redo) as an LSP change in lines and UTF-16 columns. Each frame with a new buffer version sends them as one incremental `didChange`. A server that syncs only whole documents (`textDocumentSync` Full, e.g. taplo) gets the whole text instead (`wants_full_text`, `did_change_full`; D-330).
- **Semantic tokens** (D-1124): the client lists LSP's standard token types and modifiers, and still takes any the server's legend names. A server may keep its legend to the client's list: TypeScript 7 answered an empty list with no tokens at all.
- **Capabilities:** the client keeps the server's `capabilities` and the workbench asks only for what it offers (`supports`: pulled diagnostics, semantic tokens, folding ranges, inlay hints). A server without them refuses each request, and a caller that retries would ask every frame (D-330). Servers that don't offer pulled diagnostics push them.
- **Diagnostics are pulled** (`textDocument/diagnostic`) after each change and when the server asks (refresh, or once quiescent). rust-analyzer 1.98 didn't push diagnostics after edits. A result is applied only if it's for the document version on screen.
- **A check's pushed diagnostics are throttled** (D-203). rust-analyzer republishes a file's whole growing set after every `cargo check` message, so a drain keeps only the latest set per file (`latest_diagnostics`), and sets are shown at most every 250 ms (`PUSHED_EVERY`; a timer thread wakes the UI for the last one).
- **Files changed on disk** (`LanguageServer::watch_files`, a `FileWatch`):
  - **`Own`** (the default): servers aren't told. rust-analyzer and most others watch the disk themselves when the client doesn't offer to.
  - **`Project`** (D-478): the project watcher's batches (`Analysis::files_changed`) go out as `workspace/didChangeWatchedFiles`, each file changed or, if it's gone, deleted, without registration. Java's IntelliJ server needs it: headless, IntelliJ runs no file watcher.
  - **`Registered`** (D-1122): the server is offered `workspace.didChangeWatchedFiles.dynamicRegistration` (`ServerCommand::client_watches`) and registers its own watchers (`client/registerCapability`; `oxide_lsp::watch` keeps them and matches LSP's globs and watch kinds, case-insensitively on macOS and Windows). It's told of the changes they match, excluded folders included where its watchers reach (`watch::Batch::hidden`: `node_modules`, Git's folders never), on a worker thread (`FileNotifier`), since an install brings tens of thousands of paths. A created folder goes as created, a file as changed, new or not (FSEvents keeps a file's "created" on its later changes, and TypeScript 7 ignores "created" for a file it already has). TypeScript 7 needs it: its own watcher misses packages installed after it started.
- **Companion servers** (D-519): a language may contribute a server with `companion` set, which serves the same files beside its main one (Ruff beside pyright; TypeScript 6's `tsserver` beside TypeScript 7 for its refactorings).
  - **Documents:** a document's `Doc` holds a `Doc` for each companion, with its own versions; opens, edits, saves and closes go to all of them.
  - **Problems:** a companion's (pushed or pulled, for the version on screen) are shown with the main server's, unless its `Companion::diagnostics` is off.
  - **Code actions:** asked of every server at once (`ActionsAsk`), merged once all have answered (a failure counts as none), the main server's first, each title once. Each `CodeAction` keeps its `server`, so it's resolved, and its command run, where it came from.
  - **Formatting:** a companion's, when the main server has no formatter.
  - **Missing:** a companion that isn't installed is skipped without a notice and not looked for again this run.
  - **Not asked:** completion, hover, navigation and everything else go to the main server only.
- **Commands** (D-519): a code action with a command and no edit (typescript-language-server's refactorings) runs it with `workspace/executeCommand`; the server sends the edit back as `workspace/applyEdit`, answered "applied" and made by the workbench (`Analysis::applied_edits`). Diagnostics keep their `data` to send back with code action requests (Ruff keeps each problem's fix there).
- **Indentation** (D-520): `LspClient::set_indent` keeps each document's (tab size, spaces), set from the buffer's format before `didOpen` and with each change. Formatting requests send it, and a `workspace/configuration` request for `formattingOptions` scoped to the document is answered with it (typescript-language-server formats the edits of its refactorings so).
- **Rename requests** (D-520): a server's non-standard request `_<name>.rename` with a document and position (typescript-language-server's after an extraction) becomes `LspEvent::RenameAt`. The workbench applies the command's edits, puts the caret there and starts the in-place rename after the next sync, so the main server has the new text.
- **Cancellation:** a newer completion cancels the older one (`$/cancelRequest`); a cancelled id is forgotten, so a late answer is dropped. A completion answer is used only if the caret and version are still the ones it was asked for.

**In-process servers (D-671).** `oxide_lsp::register_in_process(command, serve)` lets a `LanguageServer` whose command names a registered server run it on a thread over `std::io::pipe`s instead of a process; everything above the transport is the same. Markdown's server (`oxide-lang-markdown/src/server.rs`) is one: links, anchors, references, rename, moved files and formatting, in Rust. `Analysis::sync` starts in-process servers with the project, and completion also triggers on a server's own `triggerCharacters`.

**A server's log (D-1120).** `oxide_lsp::ServerLog` keeps what a server said and what became of it: its standard error (read a line at a time on an `lsp-stderr` thread), its `window/logMessage` and `window/showMessage` (and `showMessageRequest`, answered with no choice) by level, OxIDE's own lines (started, with the command line, folder and process id; stopping; why it didn't start) and, while `set_tracing(true)`, every JSON-RPC message both ways (from the writer and reader threads; one over 64 KB is cut). It holds 20,000 lines, dropping the oldest; readers follow it by sequence number (`since(seq)`), an atomic load while nothing's new. The workbench makes one per server and passes it to every process it starts there (`LspClient::spawn_logged`), so a restart keeps the last one's words. When a server's output ends, the reader waits for the stderr thread to finish, then reaps the process (`try_wait` for up to 2 s; the child is shared with `Drop`, which reaps too, and whichever sees it end logs it) and logs `Exited (exit code N)` or the signal, all before `LspEvent::Exited` is queued: by the time the workbench hears a server stopped, its log says why. `showMessage` is also an `LspEvent::Message`, which the workbench turns into a notice for errors and warnings. The stderr thread wakes the UI only while the log is `watched` (shown), so a chatty server costs nothing while nobody looks. `OXIDE_LSP_TRACE` still prints the messages to OxIDE's own stderr.

## 5.3 The trigram index: `oxide-index` (ADR 0012)

Find in Files asks a trigram index which files can match, and reads only those. It runs on its own thread (`IndexService`):
- **Start:** load the saved index and check it against the disk (modification time and size), or build it on every core.
- **Changes:** the project watcher's changed paths go into an overlay, which is merged into the base when it grows.
- **Saving:** 10 s after changes stop, and when the service stops.

Searches take a `Handle` on their own threads (an `RwLock` read). The UI thread never queries the index: it only forwards changed paths and reads the build's progress.

## 6. Running

```sh
cargo run --release -p core-spike          # report; --files N to resize
cargo test -p core-spike                   # incrementality tests (what re-executes after an edit)
```
