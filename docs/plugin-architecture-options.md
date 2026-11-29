# Plugins and components: what each way of running code can and can't do

For D-565. Chris's goal: **components installable separately from the IDE**, and **a framework for plugins added later** that can contribute tool windows, UI, languages and more, with **high performance**. Chris chose the UI model: **a declarative widget tree plus surfaces**, rendered natively by the host. This page gives the facts behind the other open choices (grammars, whether OxIDE's own languages become plugins, native helpers). Measured numbers are ours; others are marked as general knowledge, or as still to be measured.

## The three ways a plugin's code can run

### 1. WASM components (wasmtime, in process, sandboxed)

**What it's good at**
- **Portable:** one file runs on every platform and architecture, with no per-platform builds and no code signing per platform.
- **Safe by construction:** a plugin sees only what the host grants (its arguments, or capabilities such as "read this project", "run this program", "use the network"). A bug or a malicious plugin can't touch the user's files or memory beyond that, and a runaway call is stopped by an epoch deadline.
- **Cheap to call:** **1.5 µs a call** (D-043). Compiled by Cranelift to machine code and cached on disk, so a plugin starts in milliseconds after its first run.
- **Many languages:** Rust (best), C and C++, Go (TinyGo); JavaScript and Python through componentizers, but those are large and slow.

**Its limits**
- **Speed:** compute runs at roughly **1.2–2.5× native time** (general knowledge; our grammar measurement below is the hard number). Bounds checks and no direct SIMD beyond WASM's 128-bit set.
- **Grammars, measured (D-373):** opening a file is **1.7–2.4× slower** (2.9 → 5 ms for 1,400 lines of Rust; 28 → 48 ms for 12,700; 35 → 80 ms for 39,000 lines of TypeScript). Typing is **1.0–1.4×** (at most 0.55 ms), and the first file of a language costs about 25 ms to compile the grammar.
- **No operating system:** a plugin can't call Apple's, Microsoft's or Linux's own libraries: no Metal, no CoreFoundation, no Swift compiler, no Xcode, no loading native libraries. Anything like that must be the host's (a capability) or a native helper's (below).
- **One thread per instance:** WASM threads aren't usable in components yet (general knowledge). The host can run several instances, and long work runs on the host's worker threads, but a plugin can't parallelise inside itself.
- **4 GB of memory per instance** (32-bit addresses), plenty for a plugin's logic.
- **Data is copied across the boundary:** strings and lists are copied at memory speed, so a 5 MB file is about 1–2 ms (general knowledge; to measure). Big things (documents, trees) should stay in the host and be read in pieces through handles. A design rule, not a blocker.
- **Debugging** a plugin is harder than debugging native code (logs; wasmtime supports debuggers partially).

### 2. Native libraries (in process, full speed)

**What it's good at**
- **Full native speed,** no copying, no sandbox overhead.

**Its limits**
- **Only through a C ABI** (or Rust's own ABI with an identical compiler and shared platform libraries; see the earlier note). Fine for narrow things like a grammar (`tree_sitter_<lang>()` is already C), but impractical for a whole language's API surface.
- **No sandbox:** a library can do anything the IDE can (read every file, send anything anywhere), and **a crash or memory bug takes the IDE down.**
- **Per-platform builds:** macOS arm64 and x86_64, Windows x64 and arm64, Linux x64 and arm64, each built, signed and published.
- **macOS's library validation:** a hardened-runtime app (needed for notarisation) can load only libraries signed by **its own team**. Official libraries are fine. **Third-party native libraries would need OxIDE to turn library validation off** (an entitlement), which weakens the whole app's protection. Effectively: **native libraries for official components only.**

### 3. Native helpers (separate processes)

**What it's good at**
- **Full OS access:** compile and run Swift previews, talk to Xcode, debuggers, profilers, anything.
- **Any language:** Swift, C++, Go, Java…
- **A crash can't take the IDE down;** it's restarted.
- **No ABI problem:** it speaks a protocol over pipes or sockets, as language servers, debug adapters and coding agents already do (LSP, DAP, ACP).
- **Pictures at full speed** through shared surfaces: frames in shared memory, or a native layer on macOS. **This is how Swift previews already work** (D-333, D-347): a separate preview host process builds, runs and renders, and the IDE shows its frames.

**Its limits**
- **Cost per process:** starting one takes about 10–50 ms, and it uses about 5–30 MB of memory (general knowledge; to measure ours).
- **A message round trip** takes tens of microseconds (general knowledge; to measure). Fine for builds, previews and debuggers; too slow for per-keystroke, per-token work, which belongs in WASM or the host.
- **Per-platform builds and signing,** as native libraries.
- **macOS Gatekeeper:** a downloaded executable is quarantined and blocked unless it's signed and notarised. Official helpers are signed and notarised by OxIDE. **A third party's helper would need its developer to sign and notarise it** (an Apple developer account), or OxIDE to clear the quarantine flag after asking the user, a security trade-off.
- **Unsandboxed:** the user has to trust it (OxIDE asks before first running it, as ADR 0018 does for programs).

## How the open choices depend on these

### Grammars (native for official, or WASM for all?)
- **Official grammars** can be native libraries, because OxIDE signs them, so library validation is fine. They'd be full speed, at the cost of per-platform builds in the release pipeline.
- **Third-party grammars** can only be WASM, given library validation (2× slower to open, same typing).
- **WASM for all** means everyone is equal, with one file per component and no per-platform pipeline for grammars, at 2× open cost.
- **The deciding question:** is a 2× slower file open (milliseconds; a frame or two later colours on 4,000+ line files) acceptable for official languages, to keep components single-file and the pipeline simple?

### OxIDE's own languages as plugins?
- **What it would need,** beyond today's v1 API (languages as data, inspections, actions): tool windows (the widget tree, chosen), project sync, run configuration types and their runners, debug plans, intentions and refactorings, hierarchy, test-output readers, settings pages, and access to the project's files and to running programs (capabilities).
- **Hot paths** must stay data or host-side, never a WASM call per token or per keystroke. For example, a language's semantic-token mapping becomes a table in its manifest rather than a function. Today several `LanguageContributions` hooks are Rust functions called often; each would be reviewed as data, a WASM call off the UI thread, or host code.
- **Native-only parts** become native helpers: Swift previews and Xcode's build server (already processes), and anything calling Apple's frameworks.
- **Pros:** the API is proven by OxIDE's own use before third parties rely on it; the bundle shrinks to a core; languages update without an app release.
- **Cons:** a large porting effort (eight languages with tooling, 40-odd without), and every feature waits for its API.
- **A middle path:** port one small language end to end first (Lua or TOML), then one with tooling (Go), measuring each, before deciding on the rest.

### Native helpers: anyone, or official only?
- **Official only:** simple trust. Third-party plugins are WASM and can run only programs the user already has (with consent), such as their own language server.
- **Anyone:** third parties can ship previews and integrations like Swift's. On macOS they need notarisation or a quarantine override, and a native process is always unsandboxed: the user's trust, asked once.

## What we could measure next (a short spike) to close the gaps
1. **Plugin UI cost:** a WASM plugin building and updating a 10,000-row tree tool window through the widget tree. The time per update, against a native tool window.
2. **Data across the boundary:** handing a 5 MB document to a WASM call by copy, against reading it through a host handle in pieces.
3. **A native helper's round trip and start-up,** with a frame through a shared surface (our existing preview path), measured.
4. **A grammar loaded as a native library from disk,** against built in: checking it's the same speed, and timing the load.
