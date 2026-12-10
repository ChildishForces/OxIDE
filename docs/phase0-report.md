# Phase 0 exit report

*2026-11-21 · branch `phase-0` · decisions D-001 to D-069, ADRs 0001–0004*

## 1. Summary

Phase 0 set out to answer one question per risky area of a pure-Rust, JetBrains-class IDE (PLAN §4): **can it be built to IntelliJ's standard without a webview, JS or a JVM, and how?** Every area now has a working spike, measured numbers and a recorded decision.

- **Rendering.** Our own wgpu renderer (instanced SDF quads plus a glyph atlas) runs a 100k-line editor at 120 Hz on well under a quarter of the frame budget. No Skia, no Vello.
- **UI framework.** It's AppKit-style retained widgets (the maintainer's choice, ADR 0001) with a SwiftUI-style declarative layer on top (ADR 0003). Partial redraws are verified pixel-exact against full redraws; idle is about 0% CPU.
- **Keys, actions, menus.** An AppKit responder chain with an IntelliJ macOS keymap (ADR 0002), a native menu bar via muda, and Find Action.
- **Analysis.** salsa 0.28 in a three-tier thread model (UI / analysis / workers) keeps typing unblocked.
- **The flagship language is Rust** (ADR 0004). rust-analyzer runs out of process over LSP (D-065), with real diagnostics and completion in the editor (D-068).
- **Plugins** are WASM components on wasmtime, sandboxed and killable.

What didn't fully go to plan is in §5. The biggest open risks are in §6.

## 2. Decisions the maintainer made

| | Decision |
|---|---|
| D-002 | Proprietary licence for now |
| D-003 | macOS first, cross-platform by construction |
| D-001, D-004 | Start with renderer + text; `phase-0` branch, commit per milestone, never push |
| ADR 0001 / D-044 | **AppKit-style retained widgets** |
| ADR 0002 / D-054 | Keymap → actions → responder chain |
| D-057 | Native menus with muda everywhere, including GTK/KDE on Linux later |
| ADR 0003 / D-058 | Declarative layer: **SwiftUI model**, `macro_rules!` syntax |
| D-061 | (Noted) a full design system and public component API, needed for community plugins |
| ADR 0004 / D-062 | **Rust is the flagship**, delivered as the first **ecosystem mode** (an Illustrator-style mode switcher: Rust mode ≈ RustRover) |
| D-065 | **rust-analyzer out of process, over LSP**; an `ra_ap` helper process only if a deep feature needs the semantic model |

## 3. The architecture as decided

| Layer | Choice | Decisions |
|---|---|---|
| Window and input | winit 0.30 | D-006 |
| GPU | wgpu 30 (Metal now; Vulkan/DX12 by construction), FIFO, frame latency 2 | D-007, D-060 |
| Renderer (`oxide-render`) | Two primitives: instanced SDF quads (rounded rects, borders, shadows) and atlas glyph sprites; layered scenes; retained back buffer with scissored partial redraw; blits for scrolling | D-008, D-047, D-050 |
| Text | parley (shaping, bidi, fallback, ligatures) + swash (raster); 4 subpixel bins; mask + colour atlases; macOS weight matched to Core Text | D-010–D-013, D-019, D-069 |
| UI framework (`oxide-ui::kit`) | Retained widget tree (arena), taffy layout, precise damage, overlays, scroll views, responder chain, AccessKit, IME | ADR 0001, D-045–D-059 |
| Declarative layer (`kit::view`) | Components with state and observation, a typed diff into widgets | ADR 0003, D-058 |
| Keys and menus | `Keymap` (IntelliJ macOS) → `Action`s → `perform`/`validate`; muda menu bar; Find Action | ADR 0002, D-054–D-057 |
| Text buffer (`oxide-text`) | ropey, grouped undo, IntelliJ editing behaviours, LSP change log | D-035, D-068 |
| Editor (`oxide-editor`) | A `kit` widget with line-level damage, blit scrolling, squiggles, completion popup | D-036, D-049, D-067 |
| Incremental analysis (own) | salsa 0.28; UI / analysis / worker tiers; position-free queries; durability; cancellation | D-029–D-042 |
| Language intelligence | `oxide-lsp`: non-blocking LSP client; rust-analyzer (user's rustup binary) | D-065, D-068 |
| Plugins | WASM components (WIT `oxide:plugin`) on wasmtime: per-plugin store, no FS/network, epoch deadline | D-043 |

## 4. Budgets against measurements (M4 Max, 120 Hz ProMotion)

| Budget (CLAUDE.md) | Measured | Status |
|---|---|---|
| **Frame ≤ 8.33 ms CPU, well under** | Editor scroll over 100k lines: CPU p50 0.45 / p99 2.4 ms; random jumps (every line reshaped) p99 3.1 ms (spike 1). Tool-window slide while scrolling: p99 ~1.5 ms (D-060). Caret/selection actions: p99 ≤ 2.0 ms (D-066). | ✅ ~20–40% of budget at worst |
| **Zero dropped frames** (PLAN §2.7) | 1–2 drops per 30 s soak, all 17–33 ms waits in the compositor's drawable acquire, with frame CPU < 2 ms; launch has a ~1.5 s activation transient (D-060) | ⚠️ Not met; cause identified outside our frame work |
| **Idle ≈ 0% CPU** (≈ 0.7% with blinking caret) | 0.0% idle (spike 1); 0.20% with a blinking caret (D-060) | ✅ (powermetrics not run: needs sudo) |
| **Startup < 1 s to a usable window** | Process start → first frame 0.23 s (render-spike) | ✅ for the renderer; the full editor-spike start wasn't timed separately |
| **Typing never blocks; open-file results in a few ms** | Own salsa analysis: edit blocks the UI p99 1.8 ms, open-file diagnostics p50 0.2 ms (spike 3). rust-analyzer over LSP on a typical service: diagnostics 0.3–4 ms after an edit, completion 2.4–10 ms, key press → present p99 13 ms (D-065, D-068) | ✅ |
| **Pixel-correct partial redraw** | `editor-spike` (77 steps), `ui-spike` (8), `kit-spike` (12): 0 differing pixels against full redraws | ✅ |

Other measurements:
- **Plugin call overhead:** 1.5 µs; a killed runaway takes 10 ms; a fresh instance 0.1 ms (D-043).
- **rust-analyzer memory:** ~1 GB on a typical service, 3.5 GB on this repo (D-063, D-064).
- **Project tree:** 108k-node tree, scroll p99 0.76 ms (spike 2).

## 5. What didn't go to plan (and what we learned)

- **The renderer is fast, but the compositor drops a frame now and then** (D-060). Triple buffering didn't help. Next to try: display-link-paced frames.
- **rust-analyzer in-process was fast but rejected** (D-063–D-065): crash isolation and weekly `ra_ap` API churn. Over LSP it measured as fast or faster for editing.
- **rust-analyzer 1.98 doesn't push diagnostics after edits** (D-068): we pull them.
- **A damage bug hid behind "fast frames"** (D-066/D-067). Horizontal caret moves repainted nothing, and the timing tools reported fast frames because the status bar repainted. Fixed, with new rules: change snapshots must cover everything drawing depends on, and verifiers need one-character steps.
- **Text was 20% lighter than native macOS text** (D-069). Measured against Core Text and fixed with unhinted, dilated outlines.
- **Process incidents:**
  - scripted edits that silently missed their anchor caused bugs (D-052; rule added);
  - injected test keystrokes once went to the maintainer's own frontmost app (D-060; rule: check the frontmost app before every key, or use process-targeted menu clicks).

## 6. Open risks, ranked

1. **Breadth of the widget kit and workbench.** We have the core and about ten widgets. An IDE needs docking tool windows, editor tabs/splits, trees with columns, tables, settings forms, diff/merge views and notifications. This is where most Phase 1 UI time goes (PLAN §5 risk 1).
2. **Depth of language features over LSP.** IntelliJ-grade refactorings and inspections may need rust-analyzer's semantic model, which brings back the `ra_ap` helper and its churn (D-065).
3. **Cross-platform reality.** Windows only compiles, and Linux needs a fontconfig decision (C, via fontique), GTK menus and per-platform text matching. Nothing has run on either (D-057, D-069).
4. **Memory.** rust-analyzer's ~1 GB per project, plus our own, against IntelliJ's reputation.
5. **Accessibility and IME have only been unit-tested.** No VoiceOver session and no real Japanese/Chinese input yet.
6. **Plugin UI across the WASM boundary.** The declarative layer is the likely fit (D-061), but it's untested.

## 7. Phase 0 items left, and who they need

| Item | Needs |
|---|---|
| Energy measurement with `powermetrics` (then copy only damaged regions to the swapchain, D-047) | The maintainer (sudo) |
| Live VoiceOver and real input-method checks | The maintainer at the keyboard |
| Windows and Linux runs; LCD subpixel AA; per-platform text matching | Machines/VMs |
| Skia/Vello comparison | Recommend dropping it: the renderer's budget question is answered (§4) |

## 8. Proposed Phase 1 (for the maintainer to decide)

Phase 1's outcome in the plan: **OxIDE usable daily for Rust, dogfooded on itself.** Proposed milestones, in order:

1. **Workbench shell:**
   - the main frame with docking tool windows (Project, Problems, Terminal later);
   - editor tabs and splits;
   - status bar widgets;
   - Search Everywhere (on the action registry and file index);
   - settings persisted to disk.
2. **Project model and VFS:**
   - open a Cargo workspace, watch files (`notify`), multiple open files;
   - `cargo metadata` sync (the first piece of **Rust mode**, ADR 0004).
3. **Editor completeness:**
   - real syntax highlighting (see the decision below);
   - multi-caret, folding, soft wrap;
   - find/replace in the file;
   - go to definition, find usages, rename, hover, format, all over LSP;
   - `cargo check`/clippy on save;
   - inlay hints.
4. **Ecosystem modes ADR** (D-062) and the **design system / public component API ADR** (D-061), once the workbench exists to shape them.
5. **Terminal** (`alacritty_terminal` + `portable-pty`) and **Git basics** (gitoxide).

**Decisions Phase 1 needs from the maintainer early:**
- **Syntax highlighting engine.** tree-sitter is the industry standard but its runtime is C, which breaks "pure Rust". The options are:
  1. an exception for tree-sitter;
  2. rust-analyzer's semantic tokens for Rust plus a pure-Rust highlighter for other languages (e.g. syntect with `fancy-regex`);
  3. our own lexers.
- **Linux fontconfig** (C, via parley's fontique): accept it, or find a pure-Rust font-discovery path.
- **Phase 1 scope and order:** the list above, or a different first milestone (e.g. dogfooding sooner with fewer features).
