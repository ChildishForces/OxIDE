# ADR 0004: The flagship language

- **Status:** accepted (maintainer, 2026-11-21): **Rust first**, delivered as the first **ecosystem mode** (see Decision).
- **Builds on:** PLAN §1 (strategy), §2.6 (two backends: LSP and native), §2.15 (porting from IntelliJ CE), §4 Phase 3

## Context

PLAN §1's strategy: cover many languages through LSP/DAP at "VS Code quality", and build **JetBrains-grade intelligence for one flagship language** natively, in-process on salsa. That means PSI-level structural refactorings, a large inspection suite, ranked completion and structural search. The flagship is what makes OxIDE more than "Zed with IntelliJ keybindings". It drives Phase 1 (what we dogfood on) and Phase 3 (where most engineering goes), so it should be chosen before Phase 0 ends.

**What the Phase 0 core already assumes (D-029 to D-042):** salsa queries, position-free item IDs, library durability, rayon workers on snapshots, and cancellation. That's rust-analyzer's architecture, deliberately.

## Options

### A. Rust (recommended)
- **Engine:** embed rust-analyzer in-process through its published `ra_ap_*` crates: `ra_ap_ide`, `ra_ap_hir`, `ra_ap_syntax` (rowan), `ra_ap_vfs`. We get name resolution, type inference, macro expansion, completion, diagnostics and assists. It's salsa-based, the same model as our core, so it can share threads, cancellation and snapshots rather than running as a separate LSP process.
- **What we add (the RustRover gap):** intellij-rust's MIT-licensed inspections, intentions and refactorings, ported onto rust-analyzer's HIR (PLAN §2.15), plus IntelliJ-grade refactoring UX (preview, conflicts), structural search, a Cargo tool window and debugger visualizers.
- **Pros:**
  - the architecture matches what we've built;
  - pure Rust end to end (no JVM, no helper processes);
  - we'd dogfood OxIDE on OxIDE from Phase 1 (PLAN §7);
  - RustRover is closed-source and paid, and no open IDE offers IntelliJ-grade Rust, so the market is open;
  - intellij-rust's tests give us golden data.
- **Cons:**
  - `ra_ap_*` crates are unstable: we'd pin versions and absorb breaking changes, roughly weekly upstream;
  - rust-analyzer's salsa version may differ from ours (0.28); we'd need to align or run it as a separate database;
  - the Rust audience is smaller than Java's.

### B. Java
- **Engine:** port IntelliJ CE's Java front end (`java-psi-impl`, resolve, JLS inference) to Rust, then its ~1000 inspections and refactorings (PLAN §2.15). Or use jdtls over LSP first.
- **Pros:** the largest IDE market and IntelliJ's home ground; CE's `testData` gives thousands of golden tests; the most direct "IntelliJ clone".
- **Cons:**
  - the front end alone is years of work (generics inference, the module system, annotation processing);
  - Gradle/Maven import needs a JVM helper (Gradle's Tooling API), which breaks "no JVM";
  - we'd compete head-on with free IntelliJ CE.

### C. Kotlin
Like B, but harder: K2's front end isn't in CE in a portable form, and there's no LSP of comparable quality. Same JVM build-tool issue.

### D. TypeScript / JavaScript
- **Pros:** a huge audience; good LSP (tsserver / tsgo).
- **Cons:** native intelligence would mean reimplementing TypeScript's type checker, which is a moving target. In practice we'd stay on tsserver, so this isn't really a flagship.

### E. No flagship yet: LSP only through Phase 2
Defer the choice; build the platform on LSP for everything. Cheapest now, but Phase 1 lacks the differentiator, and the salsa core has no real consumer to prove it.

## Decision (maintainer)

**Rust, as recommended, and framed as a mode.** Like Illustrator's workspace switcher, OxIDE gets a **mode switcher**: choosing a mode turns the IDE into an ecosystem-focused product. "Rust" mode is what RustRover is (automatic Cargo sync, Cargo tool window, Rust run configurations, rust-analyzer intelligence). Other modes (Java, Python, TypeScript…) come later on the same platform.

What a mode bundles (to be designed in its own ADR when the workbench exists):
- **project model importer and sync:** e.g. `cargo metadata` on `Cargo.toml` changes;
- **language backend:** native (rust-analyzer in-process) or LSP/DAP;
- **tool windows and layout:** e.g. Cargo and Crates;
- **actions, menus and keymap additions,** contributed to the shared `ActionRegistry` / `MenuBar` / `Keymap`;
- **run configurations and debugger defaults;**
- **settings pages, inspections profile and code style;**
- **new-project templates and the welcome screen.**

This is how JetBrains builds RustRover, PyCharm and the rest: one platform plus a plugin bundle per product. Here the bundle is switchable at runtime. It argues for keeping everything above the platform **contribution-based** (registries that modes add to and remove from), which the action registry, keymap and menu bar already are.

## Recommendation: A (Rust)

It fits the architecture already built, keeps the product pure Rust, gives us an open niche (IntelliJ-grade Rust outside RustRover), and lets us dogfood from Phase 1. Java (B) can come later through jdtls over LSP, and a native Java port remains possible as a separate, larger programme.

## Consequences (if A)

> **Superseded in part by D-065 (maintainer):** rust-analyzer runs **out of process, over LSP** (the user's rustup binary), not embedded via `ra_ap_*`. A crash mustn't take down the IDE, and weekly `ra_ap` breakage isn't worth it. Measured over LSP on a typical Axum service: completion ~1–3 ms, diagnostics <1 ms while typing. An `ra_ap` helper process comes back only if a deep feature needs the semantic model. The in-process plan below is kept for the record.

- **Phase 0 exit spike:** embed `ra_ap_ide` in `editor-spike` on the analysis thread. Measure:
  - load time for this workspace;
  - completion latency;
  - diagnostics on edit;
  - memory;
  - whether rust-analyzer's salsa can live alongside ours.
- **Phase 1:** rust-analyzer in-process drives diagnostics, completion, go-to, find usages, rename and formatting (rustfmt), with LSP still used for other languages.
- **Phase 3:** port intellij-rust inspections, intentions and refactorings (MIT, keep NOTICE text) onto HIR.
