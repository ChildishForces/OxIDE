# OxIDE decision log

Every architectural or process decision, newest last. Each entry records what was decided, why, and what would make us revisit it. "User" means the decision was made by Chris; everything else was made during implementation and is open to challenge.

The overall plan lives in [`PLAN.md`](../PLAN.md). How the renderer works is explained in [`rendering.md`](rendering.md).

---

## Phase 0: process and scope

### D-001 · Phase 0 starts with the renderer + text spike (user, 2026-11-20)
Build the workspace skeleton, then a wgpu quad/glyph-atlas renderer drawing a 100k-line file at 120 Hz with frame-time stats. The UI toolkit is the project's biggest risk (PLAN §5.1), so it goes first. The threading/salsa spike follows.

### D-002 · License: proprietary for now (user, 2026-11-20)
There is no LICENSE file. Crates declare `license = "LicenseRef-Proprietary"` and `publish = false`.
- **Consequence:** porting from IntelliJ CE (Apache 2.0) or `intellij-rust` (MIT) is still allowed. We must keep their license and NOTICE text alongside any ported code and mark it as modified.
- **Revisit:** before any public release or outside contributions.

### D-003 · macOS first, cross-platform by construction (user, 2026-11-20)
Develop and measure on an Apple M4 Max (120 Hz ProMotion, Metal). Only depend on crates that support Windows and Linux (wgpu, winit, parley, swash). Windows/Linux runs come later in Phase 0.

### D-004 · Git: `phase-0` branch, one commit per working milestone, never push (user, 2026-11-20)

### D-005 · Workspace layout
- `crates/`: product crates that will survive. These follow the PLAN §3 names, e.g. `oxide-render`.
- `spikes/`: throwaway experiments that measure things. They may be deleted once their findings are recorded here.
- Settings: edition 2024, resolver 3, `rust-version = 1.92`. That is the newest MSRV among our dependencies (the parley/peniko line). The local toolchain is 1.98.
- Release builds keep line-table debuginfo, so profiles and crash backtraces stay useful.

---

## Renderer and text (spike 1)

### D-006 · Windowing: winit 0.30 (stable), not 0.31 (beta)
- 0.31 is still `beta.4`, so moving to it now would mean chasing API churn.
- **Revisit:** when 0.31 is stable, or if we need its IME or multi-window improvements.

### D-007 · GPU: wgpu 30, FIFO present, max frame latency 2, high-performance adapter
- FIFO (vsync) is the only present mode available everywhere, and it gives true 120 Hz on ProMotion.
- A frame latency of 2 keeps input-to-photon delay low without stalling the CPU.
- **API notes for wgpu 30:**
  - `Queue::present(SurfaceTexture)` replaces `SurfaceTexture::present`.
  - `get_current_texture()` returns a `CurrentSurfaceTexture` enum.
  - Bind-group and vertex-buffer layouts are now slices of `Option<_>`.

### D-008 · Renderer architecture: instanced SDF quads + glyph sprites, layered scenes
This is the approach PLAN §2.7 recommends, now implemented in `crates/oxide-render`.
- **`Scene`** holds back-to-front **layers**. Each layer has a `Vec<Quad>` and a `Vec<Sprite>`. Drawing a layer costs at most 2 draw calls: quads, then glyphs. Popups and overlays go in a new layer, so they always paint over everything submitted before them.
- **`Quad`:**
  - one instance per rectangle;
  - the fragment shader evaluates a rounded-box signed distance field for anti-aliased corners and borders;
  - `blur > 0` turns the same primitive into a soft shadow.
- **`Sprite`:** one instance per glyph. Positions are pixel-snapped and read the atlas with `textureLoad`, with no filtering.
- **Clipping:** each instance carries its own clip rect, tested in the fragment shader. This avoids scissor state changes, so batching never breaks because of clipping, and nested clips are just intersections.
- **Revisit:** if clip discards show up in GPU profiles, which would be likely only with very large overdraw.

### D-009 · Blend in sRGB space (non-sRGB surface format)
- The surface uses `Bgra8Unorm`, not `Bgra8UnormSrgb`, so blending happens on gamma-encoded values. Browsers and most native toolkits do the same.
- Blending text coverage in linear space makes light-on-dark code text look visibly thin. That matters for an IDE that defaults to Darcula.
- **Revisit:** when we add gamma-correct text with contrast and gamma tuning, which is how Skia and DirectWrite get the best of both. The LCD subpixel work (D-016) will force this decision.

### D-010 · Text: parley 0.13 for shaping and layout, swash 0.2 for rasterization
- **Parley** provides shaping (via HarfRust), bidi, font fallback and ligatures through fontique's system font discovery.
- **Swash's `Render` API** gives hinted outlines, subpixel offsets and color glyph sources in one call.
- **Skrifa** only produces outlines, so it would need a separate rasterizer.
- **Revisit:** if swash falls behind skrifa on font-format support. The Linebender stack is converging on skrifa.

### D-011 · 4 horizontal subpixel bins; snap vertically
- Each glyph is rasterized at 4 horizontal offsets, so monospace advances stay even at any x position.
- Baselines snap to whole physical pixels to keep text crisp.
- This roughly quadruples atlas entries per glyph, which is cheap: the whole 100k-line scroll touched 380 rasterizations, about 3.4% of a 2048² atlas.

### D-012 · Glyph atlas: one R8 2048² texture, shelf-packed (etagere), no eviction yet
- Color glyphs (emoji) are drawn as alpha masks for now, so they show up but are monochrome.
- **To do:**
  - an RGBA atlas for color glyphs;
  - LRU eviction or atlas growth when full (today a full atlas silently drops new glyphs).

### D-013 · Per-line shaping cache keyed by line index, bounded around the viewport
- Shaping is the dominant CPU cost: about 2.2 ms when every visible line misses the cache (see results).
- Caching the shaped lines near the viewport makes steady scrolling cost about 0.5 ms.
- The real editor will key cache entries on line content and version, not on line index.

### D-014 · Animation primitives: retargetable critically damped spring + exponential momentum
- The spring keeps its velocity when its target changes, so interrupted transitions never jump. That is PLAN §2.7's "interruptible transitions" requirement.
- Integration uses fixed 1 ms substeps, so behaviour is identical at 60, 120 and 144 Hz.
- These live in `spikes/render-spike/src/anim.rs` until `oxide-ui` exists.

### D-015 · Redraw on demand; pause on occlusion
- The event loop uses `ControlFlow::Wait` and only requests frames while something is animating. The spike measures **0.0% CPU when idle**.
- On macOS, wgpu reports `Occluded` while the window isn't visible, so we stop the frame loop until `WindowEvent::Occluded(false)`.
- **Bug this fixes:** the first version spun on `Occluded` about 8,000 times a second.

### D-016 · Deferred: LCD subpixel antialiasing, Skia comparison, Vello comparison
Grayscale antialiasing on a 2× Retina display already looks right (see snapshot). macOS itself dropped LCD antialiasing in 10.14, so it only matters on Windows and on low-DPI Linux. It will be tackled together with D-009 when Windows comes up. Building the Skia and Vello versions of the same scene stays on the Phase 0 list, but is lower priority now that the custom renderer clears its budgets by a wide margin.

### D-017 · Headless snapshots via offscreen render + readback (`Renderer::snapshot`)
- `render-spike --snapshot out.png [--popup]` renders one frame into an offscreen texture and writes a PNG. The window is created but never shown.
- **Why:** screenshots don't need screen-recording permission, and this is the seed of the golden-image UI test harness (PLAN §2.13).

### D-018 · Default editor font: JetBrains Mono via system font lookup, Menlo fallback
- JetBrains Mono is installed locally. Its ligatures are on, which is parley's default; IntelliJ ships with ligatures off.
- **To do:**
  - bundle JetBrains Mono (OFL), so rendering doesn't depend on installed fonts and golden images are reproducible;
  - make ligatures a setting.

### D-019 · Color glyphs get their own RGBA atlas and pipeline; full atlases reset after the frame (supersedes the to-dos in D-012)
- **Two atlases:**
  - mask: R8, 2048², tinted with the text color;
  - color: RGBA8, 1024², straight alpha (swash decodes sbix PNGs unpremultiplied), drawn as-is with opacity applied.
- **Pipelines:** a third pipeline (`color_sprite.wgsl`) handles the color atlas. Each layer now costs at most 3 draw calls.
- **Overflow policy:** when an allocation fails, the atlas is flagged. After the frame is submitted, `TextSystem::end_frame` clears that atlas and its cache entries, and `FrameStats::needs_redraw` asks for another frame, which re-rasterizes only the glyphs actually on screen.
  - Clearing mid-frame would let new uploads overwrite texels that sprites already emitted in the same frame still point at.
  - The cost is one frame with missing glyphs on the rare overflow.
- **Why not LRU:** "reset everything" is what WebRender and Zed both fall back to, it needs no per-glyph bookkeeping, and overflow essentially never happens at IDE glyph counts (spike: 3.4% occupancy).
- **Revisit:** if a CJK-heavy or multi-size workload overflows repeatedly. The fix then is atlas pages, not LRU.
- **Tested** by `atlas_overflow_resets_after_frame`, which uses a 64² atlas.

---

## UI layer (spike 2)

### D-020 · No UI framework yet: views are plain structs behind a `View` trait (provisional)
- `oxide-ui` has a host that runs any `View`:
  - `update(dt) -> animating`
  - `paint(PaintCx)`
  - `event(raw winit WindowEvent)`
  - `accessibility() -> TreeUpdate`
  - `accessibility_action()`
- Layout is explicit rectangles and there is no element tree. Widgets (`TreeView`, `TextInput`) handle their own events and paint.
- **Why:** choosing the framework model (a GPUI-style element tree, a retained widget tree, layout via taffy, focus and event routing) before we know what IDE widgets need would mean guessing. The spikes are there to find out.
- **Revisit:** at the end of Phase 0, with an ADR choosing the framework model. That decision should come to Chris.

### D-021 · Host structure
- An `EventLoop<UiEvent>` whose user events carry AccessKit requests.
- The window is created **invisible**, because AccessKit's adapter must exist before first show. It is shown once the GPU is ready.
- The host owns the surface, renderer, text system and scene, and runs the frame loop from docs/rendering.md §6.
- `HostOptions::snapshot` renders one settled frame offscreen to a PNG and exits.

### D-022 · While occluded, poll at 10 Hz (supersedes the occlusion handling in D-015)
- **Old behaviour:** spike 1 stopped drawing on `Occluded` and waited for `WindowEvent::Occluded(false)`.
- **The bug:** wgpu checks `NSWindow.occlusionState` itself, and right after `set_visible(true)` it can briefly read "hidden" while winit never saw the window hidden. The event never came, and the app stayed blank forever.
- **Now:** while the surface reports occluded, the host uses `ControlFlow::WaitUntil(+100 ms)` and retries. Any successful frame clears the state. Idle cost while hidden is about 10 cheap wakeups a second, with no rendering.
- **Also found:** when the macOS screen is locked, every window is occluded, so windowed benchmarks can't run. Hence D-028.

### D-023 · IME: allow when a text-accepting widget has focus; show the preedit inline
- `window.set_ime_allowed(true)` while the tree has focus, because typing starts speed search.
- **Input paths:**
  - `KeyboardInput.text` inserts plain typing;
  - `Ime::Commit` inserts composed text;
  - `Ime::Preedit` is shown inline at the caret, underlined.

  Checked against winit 0.30's macOS source: a keystroke takes one path or the other, never both.
- While composing, key events belong to the input method (arrows and Backspace edit the preedit, not our text).
- `set_ime_cursor_area` follows the painted caret, so the candidate window sits next to it.
- **Status:** unit-tested, including preedit, commit and multi-byte carets. **Not yet tried with a real input method** (Japanese Kana, Pinyin), because the screen was locked during the spike.

### D-024 · Accessibility: AccessKit 0.25 + accesskit_winit 0.34; virtualized trees expose rows near the viewport
- **Structure:**
  - Window → `Tree` → `TreeItem`s;
  - a `SearchInput` appears while speed search is open.
- **Each row exposes:**
  - label;
  - level;
  - expanded state, for directories;
  - selected state;
  - bounds, in physical px;
  - actions: Focus, Click, ScrollIntoView, Expand/Collapse.
- **Focus** follows the selected row, or the search field while it is open.
- **Virtualization:** only rows within one page of the viewport are exposed, about 150 nodes instead of 108k.
  - **Trade-off:** a screen reader can't report "row 5,000 of 108,615". Fix later with `size_of_set`/`position_in_set`. Exposing all rows would cost about 10 ms per update, which is too slow.
- **Status:** a unit test covers roles, labels, bounds, focus and actions. **Live VoiceOver testing is pending** (screen locked).

### D-025 · Tree model: node arena + flattened visible rows
- **`FileTree`:** a `Vec<Node>` with parent and children ids and a depth. Children are sorted directories first, then case-insensitively, like IntelliJ's Project view.
- **`TreeView`:** keeps `rows: Vec<u32>`, the visible nodes.
  - Expanding splices in the visible descendants and collapsing drains them, so both cost O(rows changed). Expanding all 108,615 rows takes 0.4 ms.
  - Painting touches only rows in the viewport, and labels are shaped once per node and cached near the viewport.
- **`FileTree::scan`** is a single-threaded `read_dir` walk: 108k entries in about 340 ms.
- **Revisit:** this becomes the VFS-backed project model in Phase 1, with a parallel scan and file watching.

### D-026 · Speed search follows IntelliJ semantics
- Typing in a focused tree opens "Search for:" and jumps to the first match at or after the selection.
- Matches are highlighted. Up/Down jump to the previous/next match, wrapping. Esc closes the search, and Enter toggles the row and closes it.
- **Matching:** case-insensitive. A contiguous match is preferred for highlighting, with a greedy subsequence as fallback, so "trv" matches "TreeView".
- **Speed:** existence checks use an allocation-free `Query::matches`. A test checks it accepts exactly what `match_ranges` accepts.
  - A keystroke that matches nothing scans every row. With the allocating matcher that took 9.9 ms on average (17 ms worst), over the 8.3 ms budget. Now it takes 1.5 ms (2.3 ms worst).
  - The field's "no match" red state is cached per edit, not recomputed per frame.

### D-027 · `ShapedLine` records cluster positions
- Shaping now records `(byte offset, x)` for every cluster.
- `x_for_byte` places carets, selections and match highlights; `byte_for_x` handles hit testing.
- Left-to-right text only. Bidi needs visual/logical mapping, which comes later with the editor.

### D-028 · Headless benchmarks: `GpuContext::new` takes an optional surface
- `ui-spike --bench-headless` renders frames into an offscreen texture as fast as it can, waiting for the GPU each frame. It measures CPU and CPU+GPU cost regardless of vsync or window visibility.
- Windowed benches still measure real frame pacing.

---

## Spike 1 results (2026-11-20, M4 Max, 2880×1800 @ 2×, 120 Hz)

Scenario: a 100k-line file, plus a 260 px project-tree tool window, gutter, current-line highlight, status bar, and a popup with a blurred shadow. In `--bench 10` the tool window and popup toggle every 0.75 s.
- **First half:** steady scrolling at 3000 px/s.
- **Second half:** a random jump every frame, so every visible line misses the shaping cache.

| Metric | Steady scroll | Random jumps |
|---|---|---|
| Present interval p50 / p99 | 8.33 / 9.69 ms | 8.33 / 9.12 ms |
| CPU (build scene + encode) p50 / p99 / max | 0.45 / 2.41 / 2.93 ms | 2.22 / 3.05 / 3.32 ms |
| Frames over 1.5× refresh | 3 / 579 | 0 / 579 |

- Budget at 120 Hz is 8.33 ms. Worst-case CPU uses about 40% of it.
- **Dropped frames:** the 3 drops (max interval 33 ms) did not coincide with CPU spikes; CPU max was 2.9 ms. Three earlier runs had zero drops. The likely cause is the system compositor or window activation, which needs a longer soak to confirm.
- **Idle:** 0.0% CPU, about 106 MB RSS.
- **Process start → first frame written:** 0.23 s, including GPU init and system font discovery.
- **Atlas:** 380 rasterized glyphs, 3.4% occupied.

**Conclusion so far:** the custom wgpu renderer clears PLAN §2.3's performance targets with a wide margin. That is the D-008 approach, built from wgpu, parley and swash, with no Skia or Vello.

## Spike 2 results (2026-11-20, M4 Max, headless 2560×1800 @ 2×)

The project tree is the real cargo registry source: 108,615 nodes, fully expanded. Run with `ui-spike --bench-headless`.

| Metric | Result |
|---|---|
| Scan the filesystem | ~340 ms |
| Expand all (108,615 rows) / collapse all | 0.4 ms / 0.01 ms |
| Scroll 50 px/frame, 700 frames: CPU paint + encode, p50 / p99 / max | 0.05 / 0.14 / 0.26 ms |
| Same, CPU + GPU, p50 / p99 / max | 0.21 / 0.76 / 2.6 ms |
| Speed-search keystroke, with a match / matching nothing (full scan) | ~0.00 / 1.5 ms (2.3 ms worst) |
| Next/previous match | < 0.01 ms |

**Windowed** (`ui-spike --bench`, 120 Hz, after the screen was unlocked):

| Metric | Result |
|---|---|
| Scroll, 6 s | interval p50 8.33 / p99 9.55 ms; CPU p50 0.63 / p99 1.47 / max 2.05 ms |
| Frames over 1.5× refresh | 2 / 703 |
| No-match keystroke | 3.5 ms mean, 6.1 ms max |

- **Dropped frames:** the 2 drops (33 ms) again coincided with idle CPU, the same signature as spike 1, so it's still on the soak-test list.
- **Keystroke cost:** a no-match keystroke costs more windowed than headless, probably CPU frequency or cache effects while the window is active. It still fits within one frame, but it's the first thing to move off the UI thread once we have the threading model.

A re-run of `render-spike --bench 10` had 0 drops in 1,161 frames.

**Still pending:**
- **Live accessibility check:** querying the tree through System Events needs Accessibility permission for the terminal (`osascript is not allowed assistive access`).
- **A real input method and VoiceOver:** both need a human at the keyboard.

## Open Phase 0 items
- [ ] Threading/snapshot model + salsa prototype (PLAN §2.1)
- [x] 100k-node virtualized tree with real scrolling and speed search (D-025, D-026)
- [x] IME plumbing (D-023) and AccessKit tree (D-024). Unit-tested.
- [x] Windowed `ui-spike --bench` at 120 Hz
- [ ] Live verification: Japanese/Pinyin input method, VoiceOver / Accessibility Inspector (needs Chris, or Accessibility permission for the terminal)
- [ ] Framework-model ADR: element tree, layout, focus and event routing (D-020)
- [ ] Caret blink without breaking 0% idle (timer-based wakeups)
- [x] RGBA atlas for color emoji; atlas overflow handling (D-019)
- [ ] Longer soak bench to explain sporadic dropped frames
- [ ] Windows + Linux runs
- [ ] Skia and Vello versions of the same scene for comparison (D-016)
- [ ] Gamma-correct text + LCD subpixel (D-009, D-016)
