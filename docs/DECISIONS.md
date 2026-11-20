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

## Open Phase 0 items
- [ ] Threading/snapshot model + salsa prototype (PLAN §2.1)
- [ ] 50k-node virtualized tree with real scrolling and speed search
- [ ] IME (winit `Ime` events, macOS marked text) and AccessKit tree
- [x] RGBA atlas for color emoji; atlas overflow handling (D-019)
- [ ] Longer soak bench to explain sporadic dropped frames
- [ ] Windows + Linux runs
- [ ] Skia and Vello versions of the same scene for comparison (D-016)
- [ ] Gamma-correct text + LCD subpixel (D-009, D-016)
