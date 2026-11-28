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

## Core: threading and incremental computation (spike 3)

### D-029 · Incremental engine: salsa 0.28
- Every piece of derived data is a salsa query: parse, per-file symbols, the workspace index, resolution, diagnostics.
- salsa gives:
  - memoization;
  - dependency tracking;
  - "backdating", where a re-run query that returns an equal value doesn't invalidate its dependents;
  - cooperative cancellation.

  It is what rust-analyzer runs on, so it's proven at IDE scale, and PLAN §2.1 already named it.
- **API notes for 0.28:**
  - value types derive `salsa::SalsaValue`;
  - databases are `Send` but **not `Sync`**, so share them by cloning, never by reference;
  - `Cancelled::catch` turns cancellation unwinds into `Err`.

### D-030 · Threading model: AnalysisHost and snapshots (rust-analyzer's model)
- **`AnalysisHost`** owns the only mutable database and is the only thing that applies edits.
- **`Analysis`** is a snapshot, i.e. a database clone. It is cheap, can be sent to any thread, and every query on it returns `Cancellable<T>`.
- **Applying an edit** raises salsa's cancellation flag. In-flight queries on every snapshot unwind at their next query boundary, and the edit proceeds once all snapshots are dropped.
- **No global read/write lock** (IntelliJ's model): readers never block writers for longer than it takes them to notice cancellation.

### D-031 · Keep positions out of high fan-in queries
- **The first version** had `file_symbols` return `(name, line)`. Inserting one line in a function body shifted every later function's line, so the symbol index changed, all 50,971 `resolve` queries re-ran, and diagnostics for 327 files re-ran. The open file's diagnostics took 3.3 ms.
- **Now** symbols are names in item order. A definition is `(file, item index)`, and lines are computed on demand from that file's parse (`def_line`).
- **Result:** a body edit re-runs 1 parse, 1 `file_symbols` and 1 `diagnostics`, and the open file's diagnostics take 0.28 ms.
- **The rule:** anything many queries depend on must be insensitive to edits that don't change its meaning. In practice that means no offsets or lines; use stable IDs, as rust-analyzer does with item trees and AST id maps. This will shape the real PSI/stub design (PLAN §2.4–2.5).

### D-032 · Long loops must check for cancellation; never let `Cancelled` escape a rayon iterator
- **Cancellation latency is the time an edit blocks**, so every long loop that runs without calling queries must call `db.unwind_if_revision_cancelled()`, as `symbol_index` now does per file. salsa itself checks only when fetching or verifying a query.
- **The rayon problem:** if a `Cancelled` panic escapes one rayon task, rayon still runs every remaining item, and each of them panics too. That meant about 2,000 panics, with the main thread blocked **11.7 ms per edit** (p50).
- **The fix:** catch per item and use `try_reduce`, which short-circuits. That brought it to **0.19 ms** (p50).
- Any parallel query driver in OxIDE must follow this pattern; it should become a helper in `oxide-core`.

### D-033 · Neither the UI thread nor the database should block each other: three tiers
The spike shows that even with fast cancellation, the thread applying edits sees p99 blocking of about 1.3–2.2 ms. That comes from cancellation plus salsa's revision bookkeeping and dropping stale memos. Computing the open file's diagnostics after a symbol change costs 10–15 ms (p99) when done on the calling thread. So:
1. **UI thread.** Owns document buffers (ropes, PLAN §2.3) and applies keystrokes to them instantly. It never calls salsa.
2. **Analysis thread.** Owns `AnalysisHost`. It receives edits (coalescing bursts), applies them, and hands out snapshots.
3. **Worker pool.** Runs queries on snapshots: highlighting and diagnostics for the open file first, workspace-wide work after. Results are posted back to the UI with the revision they were computed for, and stale ones are dropped.

This is how rust-analyzer's main loop relates to its client. Typing latency then depends only on the rope edit plus a repaint, regardless of analysis state.

### D-034 · Revalidation cost after any edit (resolved by D-041, D-042)
- After a body edit, re-querying all 2,000 files' diagnostics takes **15 ms** even though only 1 executes. salsa must deep-verify each memo's dependencies once per revision.
- **The usual fix is durability:** library and SDK inputs are set with `Durability::HIGH`, so memos depending only on them skip verification. That covers most code in a real project (std plus dependencies).
- **Not measured yet:** the spike corpus is all workspace code. This needs a test once there's a real project model with library roots.

### D-041 · Durability works only if library-side queries read *nothing* low-durability
- **Setup:** library files (std, dependencies) are inputs with `Durability::HIGH`. Workspace files are `LOW`. The `Workspace` input lists `libraries` separately from `files`.
- **Resolution model:** library files resolve against a `library_index` built only from library files, the way a crate can't see the workspace that depends on it.
- **The trap:** the first version had `library_index` skip workspace files by reading each file's `library` flag. Reading that flag on a workspace file is a LOW-durability read, so the whole library index, and every library file's diagnostics, became LOW. Durability then gave **zero** benefit: 14 ms to re-check 1,900 library files.
- **Fixed** by listing library files directly in the input.
- **Result** (95% of files libraries, body edit in a workspace file):
  - re-checking all library files' diagnostics: **8.5 ms → 0.02 ms**;
  - whole-workspace sweep: **10.2 ms → 1.3 ms**.
- **The rule for the real project model** (PLAN §2.2): structure inputs so that anything library-derived reaches *only* library inputs. That means separate roots, separate file lists, and no shared flags or settings that live on workspace inputs.

### D-042 · Identifier interning is immortal (`revisions = usize::MAX`)
- salsa 0.28 garbage-collects interned values by default. Reading a collectible interned value adds a LOW-durability dependency and costs a verification step later.
- **Making `Name` immortal:**
  - cut the post-edit sweep from 15 ms to 10 ms even without durability;
  - let the parallel background worker *finish* 230 of 241 whole-workspace passes while typing at 120 Hz (before: 1 of 241), with results fresh 8 ms after the last keystroke instead of 17–18 ms.
- **Cost:** interned identifiers are never freed. Identifier sets are bounded by the code base, so that's acceptable.
- **Revisit:** for interned values that churn, such as types built during inference.

---

## Editor demo (spike 4)

### D-035 · Text buffer: ropey 1.6, char indices, one selection, grouped undo (`oxide-text`)
- **Rope:** ropey 1.6, the stable line. 2.0 is still beta. Revisit when it's stable, or replace it with a SumTree if we need multi-cursor anchors that survive edits.
- **Positions are char indices**, ropey's native unit. Shaping needs byte offsets within a line, which `line_col_to_byte` and `line_byte_to_col` convert.
- **Undo** groups follow IntelliJ's behaviour:
  - consecutive typing merges until a 1 s pause, a caret move, or a newline; deletes merge the same way;
  - pastes and replacing a selection are always their own step.
- **IntelliJ editing touches:**
  - smart Home (first non-space character, then column 0);
  - Backspace in leading whitespace deletes to the previous tab stop;
  - Enter keeps the indent, plus one level after `{`;
  - Cmd+D duplicates; Cmd+Backspace deletes the line;
  - Cmd+C with no selection copies the line.
- **Not yet:** multiple carets, column selection, and soft wrap.

### D-036 · Editor prototype in `oxide-editor`; shaped lines cached by content hash
- Lines are shaped once per distinct text, keyed by hash, so scrolling and caret moves reuse the cache.
- The caret line is shaped fresh while an IME preedit is spliced into it.
- Diagnostics are drawn as JetBrains-style wavy underlines (small quads), with marks in the error stripe on the scrollbar and a hover tooltip on a popup layer.
- **Revisit:** when we add soft wrap and folding, layout must become per-visual-line, not per-buffer-line.

### D-037 · The three tiers from D-033, implemented
- **UI thread:** applies keystrokes to the rope and repaints, then sends `(version, full text)` to the analysis thread.
- **Analysis thread:** owns the salsa DB. It coalesces bursts by keeping only the newest text, applies it with `set_text` (which cancels in-flight work), and spawns a rayon job on a snapshot.
- **Workers:**
  1. the open file's diagnostics, posted back immediately via `Waker`, a winit user event;
  2. then the whole workspace, in parallel with the D-032 short-circuit.
- The UI applies results tagged with a version at least as new as what it shows.
- **Cost of sending full text per keystroke:** fine for typical files. Large files will need incremental edits (ranges) instead.

### D-038 · `ShapedLine` cluster positions: record each shaped Run once
- **Bug:** a parley `GlyphRun` is one *style span* of a shaped `Run`, but `run().visual_clusters()` iterates the whole Run. Recording clusters per GlyphRun duplicated entries at the wrong x positions, so carets and squiggles on multi-color lines were drawn far to the right.
- **Fixed** by iterating each Run's clusters once. The `cluster_positions_across_styled_runs` test covers it.

### D-039 · Horizontal scroll is bounded by the longest line
- `max_scroll_x` is the longest line's width plus 2 columns, minus the text viewport. When every line fits, the editor doesn't scroll horizontally at all.
- **Reported by Chris:** the demo could scroll right forever.
- `Buffer::longest_line_chars()` is cached per buffer version and computed lazily, O(lines) after an edit and only when horizontal extent is needed.
- **Width is approximate:** chars × monospace cell width, so wide CJK glyphs undercount.
- **Revisit:** with soft wrap, which removes horizontal scrolling, or for very large files, which need an incrementally maintained maximum.

### D-040 · Caret blink via timed redraws (`PaintCx::redraw_at`)
- Paint can request a redraw at an instant. While nothing animates, the host sleeps with `ControlFlow::WaitUntil` until then.
- The caret blinks at IntelliJ's default 500 ms, is solid while typing (input resets the phase), and stops blinking when the window loses focus.
- **Idle cost:** two full repaints a second, about 0.7% CPU on the M4 Max (0.07 s of CPU per 10 s).
- **Revisit:** partial redraw of just the caret rectangle would make that near zero, if battery profiling ever cares.

---

## UI framework

### D-044 · AppKit-style retained widget tree (user, 2026-11-21)
- **Supersedes D-020's "no framework yet".** Full rationale and design are in `docs/adr/0001-ui-framework-model.md`.
- **The design:**
  - a retained widget tree in an arena;
  - taffy layout;
  - drawRect-style immediate drawing per widget;
  - a responder chain;
  - dirty-rect redraw into a persistent back buffer;
  - layer-backed widgets later;
  - a SwiftUI-style declarative layer for simple views later.
- **Chosen for:** developer experience (Chris knows AppKit well) and energy, since only changed regions redraw.

### D-045 · `kit` core implementation choices
Full walkthrough in `docs/ui-kit.md`.
- **Arena with generational `WidgetId`s.** During a callback the widget is *taken out* of its slot, so `EventCx::widget_mut` can reach other widgets safely: target/action without `Rc<RefCell>`.
- **Responder chain:**
  - keys and IME bubble from the first responder to its ancestors, then to `WindowDelegate::key_down`;
  - a mouse-down bubbles from the hit widget, and whichever widget handles it captures the drag;
  - clicking focuses the nearest focusable ancestor;
  - Tab and Shift-Tab walk the key-view loop in tree order.
- **Widgets own their focus redraw.** The tree doesn't invalidate whole frames on focus changes. Doing so made a click in the 100k-row list repaint the entire list; now only the selected row repaints.
- **Damage is a list of rects**, like AppKit's `getRectsBeingDrawn`:
  - overlapping rects merge, and beyond 8 rects they collapse to a bounding box;
  - the scene is built only for widgets that intersect a rect, under the rects' bounding-box clip;
  - the renderer draws one scissor pass per rect.
- **Persistent back buffer** (`View::retained_backbuffer`):
  - damage is rendered with `LoadOp::Load` and then copied whole into the swapchain image;
  - with no damage there's no render and no present.
- **Hit slop:** `Widget::hit_slop` gives the 1 px split divider a 6 px grab strip that takes priority over its neighbours.
- **Debug:** Cmd+Shift+F flashes repainted regions, like Quartz Debug.

### D-046 · Occlusion polling must not request redraws from `about_to_wait` (fixes D-022)
- **The bug:** D-022's "poll at 10 Hz while occluded" called `request_redraw()` in `about_to_wait`. winit delivers that immediately, ignoring `WaitUntil`, so a hidden window (for example with the screen locked) **spun at 100% CPU**.
- **Fixed** by requesting the retry from `new_events` only when the cause is `ResumeTimeReached`.
- **Measured** with the screen locked: 0.06 s of CPU per 8 s.
- Every binary built before this fix still has the bug, so `cargo build --workspace` after pulling.

### D-047 · Dirty rects: correct and precise; idle CPU unchanged (fixed per-frame overhead dominates)
**Correctness.** `kit-spike --verify-partial` does three things:
1. renders a full frame;
2. interacts through the real event paths: selects a row, hovers another, types into the focused field;
3. re-renders only the damage over the old frame and compares it with a from-scratch render.

The result is **0 differing pixels of 3.6M**. Damage was 4 rects covering **4.5% of the window**: two list rows, the path label and the field.

**Idle with the caret blinking:**
- 2 repaints a second, each about 0.9% of the window.
- CPU is about **0.7%**, the same as the full-repaint editor demo (0.7%).
- The cost of a blink frame is dominated by fixed overhead: the event-loop wake-up, acquiring the swapchain image, a **full 14.6 MB back-buffer copy**, present, and the compositor. Drawing is no longer the cost.
- The GPU now shades about 1% of the pixels per blink instead of 100%, which should show up as GPU energy rather than CPU time.

**Next steps:**
- measure energy with `sudo powermetrics --samplers gpu_power,cpu_power`, which Chris needs to run;
- remove the full copy, for example with a `CAMetalLayer` that keeps its contents (`presentsWithTransaction` / platform layer), as Core Animation does for AppKit, or by blinking the caret in a separate small layer;
- for caret blink specifically, a GPU-composited caret layer would avoid scene work altogether.

### D-048 · Artifact-free live resize on macOS (reported by Chris)
- **The symptom:** while a window is being resized, its content momentarily shrinks or grows.
- **The cause:** AppKit applies the new window size immediately, but our frame for that size arrived later, via `RedrawRequested`. In between, Core Animation shows the *previous* drawable **scaled** to the new size.
- **The fix, as in Zed/GPUI:**
  1. **Contents gravity top-left** on the `CAMetalLayer`, set once at startup. A stale drawable is pinned at its real size and never scaled.
  2. **Draw synchronously inside `WindowEvent::Resized`**, rather than waiting for a redraw request.
  3. **`presentsWithTransaction = true` during a live resize**, so the frame drawn in the resize event is presented in the same Core Animation transaction as the window's new size. It switches back off 200 ms after the last `Resized`, because it adds latency (wgpu waits until the frame is scheduled).
- **Access:** the layer is reached through `wgpu::Surface::as_hal::<Metal>()`, in `crates/oxide-ui/src/platform/macos.rs`, using the same objc2-quartz-core 0.3.2 as wgpu-hal. Other platforms get no-ops.
- **Verified:**
  - `kit-spike --resize-test` resizes its own window continuously for 3 s with no errors;
  - a screenshot mid-resize shows content laid out at the current size, not stretched.
- **Still needs Chris** to drag-resize by hand, since a programmatic resize isn't exactly AppKit's live-resize loop.

### D-049 · The editor is a `kit` widget with precise, verified damage
- **The port:** `oxide-editor`'s `EditorView` now implements `kit::Widget`, and `editor-spike` runs it in a `KitWindow`. The status bar is made of `Label`s, kept current by the window delegate; the analysis thread is unchanged.
- **How damage is worked out:** each event snapshots the view state before and after (version, caret line, selection lines, scroll, preedit, hovered diagnostic) and invalidates only the difference:
  - edited, caret and selection rows;
  - everything below an edit that changes the line count;
  - the whole editor only for scrolling or a gutter-width change.
- **Caret blink** uses `DrawCx::set_needs_display_in_at`, which redraws only the caret's rect.
- **Diagnostics:** `set_diagnostics` returns the rows whose problems changed plus their error-stripe marks. The delegate applies them through `WidgetTree::get_mut_quiet` + `invalidate`. A full-height stripe rect would merge with every row and repaint 97%.
- **Rows are full width,** because the current-line highlight and the selection run under the scrollbar track.
- **Verified** by `editor-spike --verify-partial`, which runs 10 scripted interactions through the real event paths. **Every step is pixel-identical to a full redraw.**

| Interaction | Repainted |
|---|---|
| Typing, IME preedit, IME commit | 2.3% |
| Click elsewhere | 4.7% |
| 3-line drag select | 11.6% |
| Diagnostics arrive / change | 4.7% / 2.3% |
| Tooltip show / hide | 3.4% / 3.3% |
| Newline | 97%, since every line below moves |

- **Revisit:** for newlines and scrolling, a GPU blit of the shifted pixels (as `NSView` `scrollRect:by:` does) or layer-backed scrolling would cut the 97% to one or two rows.

### D-050 · Scrolling moves pixels instead of repainting (`scrollRect:by:`)
- **API:** `EventCx::scroll_rect(rect, dx, dy)` queues a **blit**: a move of the back buffer's existing pixels. It also moves any damage already queued inside the rect, and invalidates only the newly exposed strip.
- **Host:** before rendering the frame's damage, the host runs each blit as two GPU copies through a same-sized scratch texture (`Renderer::blit`), since a texture can't be copied onto an overlapping region of itself.
- **Exactness:** scroll offsets are snapped to whole device pixels, so moved pixels are identical to a fresh render.
- **Editor:**
  - vertical scroll moves gutter and text together; horizontal scroll moves only the text;
  - a single-line insert or join moves only the text below the edit, because line numbers stay put;
  - the scrollbar is its own column, so its full-height repaint never merges with row repaints;
  - diagnostics shift with edited lines (like IntelliJ range markers) until fresh analysis arrives, which also keeps the moved squiggles identical to a fresh render.
- **`ListView`** scrolls by blit too.
- **Verified:** `editor-spike --verify-partial` (14 steps) and `kit-spike --verify-partial` are **pixel-identical** to full redraws.

| Interaction | Repainted before | Repainted now |
|---|---|---|
| Wheel scroll of 7.3 lines | 100% | 20% (the exposed strip) + 1 blit |
| Scroll up 2.6 lines | 100% | 9% + 1 blit |
| Newline / line join mid-file | 97% | 10% + 1 blit |
| List scroll of 5.3 rows (kit) | the whole list | the exposed rows + 1 blit |

- **Still a full repaint:** multi-line pastes and undo of them fall back to repainting from the edit down.

### D-051 · The project tree is a `kit` widget; the root widget fills an internal window node
- **The port:** `oxide_ui::tree::TreeView` now implements `kit::Widget`, and `ui-spike` runs it in a `KitWindow`. The window has a split view, a detail pane kept current by the delegate, a status bar, and Cmd+E / Cmd+Shift+E as delegate shortcuts. The data model, matching and speed search are unchanged.
- **Damage:**
  - selection: two rows;
  - scroll: blit;
  - expand/collapse: from the toggled row down. It's a discrete action, so simpler beats a blit there.
  - speed search: the tree, since highlights change on every visible row.
- **Verified** by `ui-spike --verify-partial`, 8 steps, all pixel-identical. In window terms:

| Step | Repainted |
|---|---|
| Select | 1.3% |
| Scroll | 1–3% + blit |
| Expand / collapse | about 24% |
| Search | about 26%, the whole tree pane |

- **Headless:** scrolling 116k rows costs 0.23 ms per frame CPU+GPU (p50).
- **Framework bug found:** a root widget with no children got a zero-size frame, because taffy doesn't apply the root override to a leaf. The tree now has an internal window layout node that the root widget fills, like `NSWindow`'s content view. Covered by `leaf_root_gets_window_size`.
- **API changes:**
  - `AccessCx` now carries the widget's `bounds`, so accessibility doesn't depend on a previous draw;
  - `TextInput::paint` takes a scene and text system instead of the host's `PaintCx`, so `kit` widgets can use it.

### D-052 · Overlays (popups) are a `kit` layer; completion lookup in the editor demo
- **API:** `WidgetTree::show_overlay(widget, anchor, OverlayOptions)`, `move_overlay` and `close_overlay`, plus `EventCx::close_overlay` for popups that close themselves. This is the `NSPanel`/`NSPopover` role.
- **Layout and placement:**
  - each overlay is laid out at its intrinsic size inside an internal host node, the same taffy leaf-root issue as D-051;
  - it's placed below or above the anchor, flips when there isn't room, and is clamped inside the window.
- **Drawing and damage:**
  - overlays draw on their own scene layer above everything and are hit-tested first;
  - showing, moving, resizing or closing one repaints its old and new areas, including `Widget::overdraw` (the shadow).
- **Input:**
  - `takes_keys_first` gives keys to the overlay before the first responder, which is IntelliJ's lookup model: arrows and Enter go to the list, other keys keep typing in the editor;
  - `dismiss_on_outside_click` closes the overlay, and the click still reaches what's underneath.
- **Widgets:**
  - `Popup`: rounded panel with border and shadow;
  - `PopupList`: wrapping Up/Down, PageUp/Down, Enter/Tab accept, Escape closes, a click accepts, a selection change repaints two rows, and an accessibility list box.
- **Editor demo:**
  - typing an identifier opens a lookup of matching workspace functions (case-insensitive prefix, shortest first, at most 200);
  - the lookup is anchored at the **start of the word**, as IntelliJ does, so it doesn't move while you type;
  - moving the caret closes it, and accepting replaces the prefix as one undo step.
- **Bug found:** overlays closed during dispatch were never removed. The edit that was meant to process pending closes in `apply_focus` had silently not applied, because rustfmt had reformatted its anchor text. Now covered by the editor verifier's accept step.
- **Verified:**
  - `editor-spike --verify-partial` is now 20 steps, including show, re-filter (resize), move, accept-and-close, and outside-click dismissal, all pixel-identical;
  - unit tests cover placement, flipping, hit priority, dismissal and key routing.

### D-053 · Keys for a key-taking overlay go through the overlay's own responder chain (fixes D-052)
- **Reported by Chris:** pressing an arrow key with the completion popup open dismissed it and moved the caret.
- **The cause:** `takes_keys_first` sent the key only to the overlay *root*, the `Popup` container, which ignores keys. The key then fell through to the editor, the caret moved, and the delegate closed the popup.
- **The fix:** keys are delivered inside the overlay deepest-first, then up to its root, before the first responder sees them (`send_into`).
- **Test:** `overlay_keys_reach_the_handling_child_not_just_the_container` (a container overlay with a key-handling child) failed before the fix and passes after.
- **Lesson:** the pixel verifiers can't synthesize key presses (winit's `KeyEvent` has private fields), so key routing needs unit tests with probe widgets that log what they receive.

### D-054 · Keymap, actions and an AppKit responder chain (ADR 0002, user)
- **Chris asked** for key handling to work like AppKit's responder chain. The design is recorded in `docs/adr/0002-keymap-actions-responder-chain.md`, accepted.
- **What landed:**
  - `kit::action`: `Action`, `Keystroke` (built from the key *without* modifiers), and `Keymap::default_macos()` mirroring IntelliJ's macOS keymap for the implemented commands;
  - `Widget::perform` / `validate` / `can_resign_focus`;
  - `WidgetTree::perform_action` / `validate_action`: key-taking overlays deepest-first, then the first responder and its ancestors;
  - `KitWindow::perform_action`: then the window's built-ins (`insertTab` / `insertBacktab` → key-view loop, `debug.flashRepaints`), then the delegate.
- **Dispatch rule:** a mapped keystroke becomes actions; anything else is delivered raw for text input.
- **Ported:** the editor (every command), tree, list, popup list, text field (`TextInput::perform`) and button. Raw keys now only insert text.
- **Shortcut changes:**
  - expand/collapse all are IntelliJ's `cmd+=` / `cmd+-`; the demo's `cmd+E` hook is gone, and the tree handles them itself;
  - the repaint flash moved to `cmd+alt+shift+f`, because `cmd+shift+f` is IntelliJ's Find in Path.
- **Testing:** widget behaviour is now unit-tested through actions. That covers dispatch order, overlay priority, focus refusal, editor commands, Escape travelling on when there's nothing to cancel, and the popup taking arrows before the editor. It closes the gap noted in D-053.
- **Pixel verification:** `editor-spike --verify-partial` is now 22 steps, including actions, all identical.
- **Not yet:**
  - two-stroke chords;
  - importing IntelliJ's keymap XML;
  - an application-level responder past the window delegate;
  - menus and Find Action built on `validate_action`.

### D-055 · Find Action (⇧⌘A) on top of actions; action registry
- **`ActionRegistry::standard()`:** titles for the implemented actions, in IntelliJ's wording ("Duplicate Line or Selection", "Move Caret to Line End with Selection").
- **`Keystroke::display_mac()`:** shortcuts in menu notation, e.g. `⌘D`, `⌥⇧←`, `⇧⌘A`.
- **`cmd+shift+a`** is bound to `ide.findAction`, as `GotoAction` is in IntelliJ.
- **`widgets::FindAction`:**
  - search field with IME;
  - fuzzy matches via the tree's `match_ranges`: contiguous first, then enabled, then shorter titles;
  - match highlighting, shortcuts, and greyed "not available" entries from `validate_action`;
  - arrows, page keys, Enter and Escape as actions; height follows the number of results.
- **Running the action:**
  - accepting closes the popup, restores the previous focus (`EventCx::focus`), and queues the action with `EventCx::dispatch_action`;
  - `KitWindow` runs queued actions after each event through its full `perform_action`, so window built-ins and the delegate are reachable, not just widgets.
- **Rename:** `widgets::Action` (the button callback type) became `widgets::Callback`, so `Action` means only a command.
- **Verified:**
  - unit tests: filtering, shortcut text, Enter dispatching, disabled entries not running, Escape, arrows and Backspace;
  - `editor-spike --verify-partial`, now 26 steps: open, type, Enter (**Duplicate Line actually runs in the editor, and focus returns**) and Escape, all pixel-identical;
  - `OXIDE_VERIFY_PNG_DIR=dir` saves each step's frame for visual inspection.

### D-056 · A reusable scroll view (`NSScrollView`)
- **`widgets::ScrollView` + `Document`**, built with `scroll_view(tree, parent, style)`. Any widget subtree can now scroll; widgets no longer have to virtualize just to scroll.
- **New `Widget` hooks:**
  - `content_offset()`: the tree subtracts it when placing children (layout and `place_subtree`), so frames stay in window coordinates and hit testing and accessibility need no changes;
  - `draw_over()`: drawn after the children (overlay scrollbar);
  - `scroll_to_reveal(rect)`: called on ancestors when a widget gains focus (`WidgetTree::reveal`).
- **New context calls:** `EventCx::content_scrolled(dx, dy)` shifts descendant frames without re-running layout; `EventCx::children` / `frame_of`; `DrawCx::child_frames()`.
- **Damage:** scrolling blits the content rect and repaints the exposed strip plus a separate 10 px scrollbar column (never merged with rows, per the damage rules). Offsets snap to device pixels.
- **Layout fix:** the scroll view is a flex *column*. As a row, the document was stretched to the viewport on the cross axis and there was nothing to scroll.
- **Bug found by the verifier:** the thumb was missing from incremental frames because the scroll view only learned its document size in `event`; the first paint had size 0. `DrawCx::child_frames()` fixes it. Cost: one small `Vec` per drawn widget per paint; revisit if paint profiles show it.
- **Verified:**
  - unit tests: scrolling moves frames, records one blit excluding the bar, hit testing follows, clamps at the end; focusing an off-screen field reveals it;
  - `kit-spike --verify-partial`, now 6 steps (the detail pane is a scroll view of 40 settings rows): all 0 differing pixels. Revealing a far field repaints 65.9% because the jump is larger than the viewport, so there's nothing to blit;
  - `editor-spike` and `ui-spike --verify-partial` unchanged: 0 differing pixels.
- **Revisit:** horizontal thumb and thumb dragging; animate reveal; elastic overscroll.

### D-057 · Native menus with muda, built from actions (user)
- **Decision (Chris):** use `muda` for the application menu bar on every platform. On Linux, use the native toolkit menus (GTK, and KDE's global menu), even though that means a C dependency there. Linux comes later; I had recommended a kit-drawn menu on Windows/Linux to avoid GTK.
- **Now:** `muda` 0.21 (`default-features = false`) on macOS and Windows only. Linux has a no-op `NativeMenu` until the Linux port, where we enable muda's `gtk3` feature and look at KDE's global menu (dbusmenu), which muda doesn't do.
- **Model (`kit::menu`):** a portable `MenuBar` of `Menu`s holding `MenuItem::Action`, `Separator`, `Submenu` or `System` items (About, Services, Hide, Quit, Minimize, Zoom, Full Screen, …). `MenuRole::Window`/`Help` become macOS's Window menu (window list) and Help menu (search field). `MenuBar::standard` is IntelliJ's main menu for the actions we have.
- **One source of truth:**
  - titles come from the `ActionRegistry`;
  - shortcuts come from the `Keymap`, as logical-key accelerators (`KeyAccelerator`), so they follow the keyboard layout;
  - choosing an item calls `KitWindow::perform_action`, the same path as its keys;
  - enabled state comes from `validate_action` (`validateMenuItem:`).
- **Only Cmd/Ctrl shortcuts become key equivalents.** AppKit gives key equivalents to the menu before the view, so a plain key (arrows, Backspace, Escape) in a menu would bypass the editor and the input method.
- **Validation runs after every event**, because a key equivalent checks the enabled state the moment the key is pressed. Only items whose state changed touch AppKit. **Measured:** 13 items against the editor's responder chain cost **0.41 µs per event** (`editor-spike --verify-partial` prints it).
- **`OXIDE_LOG_ACTIONS=1`** logs every keystroke, menu choice and action performed.
- **Verified live on macOS** (System Events driving `editor-spike`):
  - the menu bar shows File, Edit, View, Window and Help, with the right titles and enabled states;
  - ⌘D and ⌘⌫ arrive as menu events and run exactly **once**; the keymap doesn't see them again;
  - arrows still go through the keymap;
  - clicking Undo and Find Action… runs them;
  - with Find Action's field focused, Edit › Undo is disabled, so ⌘Z falls through to the keymap and nothing handles it.
- **Checked:** `cargo check --target x86_64-pc-windows-msvc` passes; not run on Windows.
- **Couldn't check:** a Linux cross-check stops earlier, in `fontique`'s fontconfig build (parley's Linux font backend, a C library). That's pre-existing, not from menus; it's added to the Linux open item.
- **Not yet:**
  - context menus (muda has them; IntelliJ draws its own popups, so decide when we need them);
  - the macOS app menu is named after the process until we have an app bundle;
  - a Settings… item (⌘,).

### D-058 · The declarative layer: SwiftUI model, `macro_rules!` syntax (user)
- **Decision (Chris), ADR 0003:** option A: a component's `body` re-runs when state it read changes, and the new view tree is diffed into the existing widgets. Syntax: `macro_rules!` sugar (`vstack![..]`, `hstack![..]`) over plain functions.
- **Module `kit::view`:**
  - `View` (`build` / `rebuild(prev)` / `teardown`): each view owns exactly one widget slot in its parent; `ViewSeq` covers tuples (up to 16), `Option` (`cond.then(|| ..)`) and `Vec` (by position);
  - `Component: Clone + PartialEq` with `fn body(&self, cx: &mut ViewCx) -> impl View`; a blanket impl makes every component a view;
  - `State<T>` (`Copy`, also the binding type) from `cx.state(|| init)`. Hooks are ordered, as in React;
  - `AnyView` via `.boxed()` for `if`/`else` arms of different types (a type change replaces the widget);
  - `hosting(tree, parent, component)` (`NSHostingView`) and `embed(|| widget)` go both ways between declarative and imperative;
  - views: `label`, `button` (`.on_click`, `.action(Action)` through the responder chain), `toggle`, `text_field`, `vstack`/`hstack` (leading-aligned by default, since IDE forms are), `spacer`, `divider`; modifiers `.padding`, `.frame`, `.grow`, `.background`.
- **Observation:** `State::get` while a body runs, or while its views are built, subscribes that component. `set` marks subscribers dirty (equal values are ignored). `view::flush(tree)` re-renders dirty components outermost first; `KitWindow` calls it after every event and in `update`. A child component re-runs only if its props changed (`!=`) or its own state did.
- **Store:** thread-local; `State` handles are generational keys, so closures capture them by copy. State is dropped with its component (a hidden `Option` subtree starts fresh when shown again, as in SwiftUI).
- **Layout damage changed (all of `kit`):** a frame change used to force a full redraw. Now the tree invalidates the old and new frames, plus overdraw, of each widget that moved. Without this a label changing width would repaint the window. `Button` and `Toggle` now declare `overdraw` (3 px focus ring).
- **New kit widget:** `Toggle`, a checkbox. Click or Space toggles it; only the box repaints; it exposes the AccessKit `CheckBox` role and handles `Click`. The check mark is a glyph (quads can't draw diagonals).
- **Widget setters added for the diff:** `Label::set_color` / `set_size`, `Button::set_title` / `set_on_click` / `title`, `TextField::set_text` / `set_width` / `set_on_change`. `TextField::on_change` now receives the new text.
- **Verified:**
  - unit tests (`kit/view/tests.rs`):
    - a click re-runs exactly one body and repaints only the label and button, never the title;
    - no change runs nothing and paints nothing;
    - a child's state re-runs only the child;
    - `Option` inserts and removes widgets, and state is dropped with them;
    - typing into a bound field updates dependent labels and child props without resetting the field;
    - lists grow and shrink; `.boxed()` swaps widget types;
  - `kit-spike --verify-partial`, now 10 steps with a declarative Appearance section; all **0 differing pixels**:

    | Step | Repainted |
    |---|---|
    | font size + | 0.9% |
    | typing into the bound field | 1.6% |
    | toggle inserting a row | 68.2% |
    | toggle removing it | 68.2% |

    The insert and remove figures are high because everything below the new row moves; blitting moved content is a possible later improvement;
  - `editor-spike` and `ui-spike --verify-partial` are still 0 differing pixels with the new layout damage.
- **Not yet:**
  - keyed `ForEach` (lists match by position);
  - declarative `list` / `scroll` / `split` wrappers;
  - environment values (theme, fonts) passed down implicitly;
  - animations on state change;
  - a `#[derive]` for components with no props.
- **Revisit** if bodies get expensive: memoize child views by value (`.equatable()`-style) before reaching for signals (option B).

### D-059 · Focus rings aren't clipped: overdraw-aware clipping, panels don't clip
- **Bug (Chris):** focus rings of controls next to a container's edge were cut off. Two causes:
  1. a widget that clips clipped at its bare frame, even though it declares `overdraw` (`Toggle`'s ring is 2 px outside its frame);
  2. every `Panel` (including each declarative stack and padding wrapper) clipped its children at its frame.
- **Fix, following AppKit:**
  - a widget is clipped and culled to its frame **grown by `overdraw()`**;
  - `Panel` no longer clips by default, like `NSView.clipsToBounds = false`; `.clipping()` opts in. Scroll views, lists and popups still clip their content;
  - `Button` drops its "don't clip" workaround and relies on `overdraw` (3 px) like `Toggle`.
- **Cost:** non-clipping panels are always visited when painting (their children cull themselves). That's a few hundred nodes in the spikes; not measurable in the verifiers.
- **Verified:**
  - `kit-spike --verify-partial` has two new steps, "focus ring: toggle" (0.1%) and "focus ring: button" (0.3%). Both put a ring at a container's edge and are 0 differing pixels, so there's no clipping and no stale ring;
  - the frames, viewed via the new `OXIDE_VERIFY_PNG_DIR`, show complete rings;
  - the other verifiers are unchanged at 0 differing pixels.
- **Also:** `kit-spike` gains `OXIDE_VERIFY_PNG_DIR` (as `editor-spike` has) and `OXIDE_VERIFY_DAMAGE` (prints each step's damage rects).

### D-060 · Tool-window slide during 120 Hz scrolling: the PLAN §2.7 test, a host spin fix, and dropped frames explained
- **What PLAN §2.7 asked:** slide a tool window during 120 Hz scrolling over a 100k-line file, with zero dropped frames as the target.
- **Built:**
  - `split_view` panes animate: `set_leading_visible(tree, split, visible, animated)` takes 180 ms with a cubic ease-out, snapped to device px, and is reversible mid-slide. The divider hides with a collapsed pane;
  - the layout really changes every frame: the editor is re-laid out and repainted, with no compositing trick;
  - `WidgetTree::start_animation(id)` and `set_needs_layout()` start animations from outside an event; `WindowDelegate::update` lets a delegate drive frames;
  - `editor-spike` has a Project tool window (`FileTree::scan_with` excludes `target` and `.git`; 121 entries in 0.5 ms). It's toggled by ⌘1, `toolwindow.project`, IntelliJ's `ActivateProjectToolWindow`, which is also in View › Tool Windows › Project. ⌘1 shows and focuses it; pressed again while it's focused, it hides it and refocuses the editor.
- **Bench:** `editor-spike --bench-slide SECS` scrolls a 100,062-line file at 1200 px/s through the real scroll path (blits) every frame, reversing at the ends, and toggles the tool window every 0.75 s. It's windowed and runs at 120 Hz on this Mac.
- **Host bug found (fixed):**
  - an animating frame with nothing to draw returns before presenting, so it never waits for vsync;
  - `about_to_wait` then requested the next frame at once, so the host spun at 100% CPU with `dt ≈ 0`. Here that meant scroll steps of `speed × dt ≈ 0`, so it stayed stuck;
  - such frames now wait one refresh (`WaitUntil` + `new_events`, the D-046 pattern).
  - (The first bench run also had a bug of mine: it treated "scroll handled" as "scroll moved" and got stuck at the top.)
- **Results.** Three 30 s soaks after a 1.5 s warm-up, double-buffered:

  | Run | Frames | Dropped | Max interval | CPU mean | CPU p99 | CPU max |
  |---|---|---|---|---|---|---|
  | 1 | 3598 | 2 | 24.3 ms | 0.53 | 1.57 | 1.93 ms |
  | 2 | 3599 | 1 | 16.7 ms | 0.52 | 1.58 | 1.87 ms |
  | 3 | 3598 | 1 | 33.0 ms | 0.52 | 1.46 | 1.76 ms |

  **CPU is far inside the 8.33 ms budget even while relaying out and repainting the editor during the slide. Zero drops was not met:** 1–2 per 30 s.
- **Dropped frames explained (the long-standing soak item):**
  - `OXIDE_TRACE_STALLS=1` (new) shows every steady-state drop is a 17–33 ms wait inside `get_current_texture` (Core Animation's `nextDrawable`), while that frame's CPU is under 2 ms. The compositor occasionally holds drawables; our frame work is never late;
  - **launch:** the first ~0.25 s always has 60–180 ms gaps while the window activates, and one run in three hits the 1 s `nextDrawable` timeout at about 1.2 s. The bench now excludes a 1.5 s warm-up and reports it separately.
- **Triple buffering tried and rejected:** with max frame latency 3, the three runs dropped 2, 0 and 2 frames, against 2, 1 and 1 with latency 2. No improvement, and one more frame of input latency, so latency stays at 2.
- **Idle after the host change:** 0.20% CPU over 10 s with a blinking caret (budget ~0.7%). The window was probably behind another app, which lowers this.
- **Incident:** live-testing ⌘1 with System Events `keystroke` sent a few keys (⌘1, ↓) to Chris's frontmost app (OpenIDEA) instead of the spike, because activating an unbundled process is unreliable. CLAUDE.md now says to check the frontmost app before every injected key, or use process-targeted menu clicks. ⌘1 was then verified through View › Tool Windows › Project clicks (handled three times) and a unit test of the slide.
- **Revisit:**
  - investigate the drawable waits: `CAMetalLayer.displaySyncEnabled`, `CADisplayLink`-paced frames instead of acquire-paced ones (PLAN §2.7), or `maximumDrawableCount`;
  - an overlay-style slide (tool window over the editor) if relayout ever gets expensive;
  - a declarative-friendly tool-window API in the workbench.

### D-061 · A design system and a public component API (user, noted)
- **Chris:** we'll need to define a full design system and properly define every reusable component, especially because they'll become a **public API for community plugins**.
- **Not now:** the Phase 0 widgets and views are prototypes; their names and setters will change.
- **When we do it, cover:**
  - design tokens (colour, type, spacing, radii, focus rings), importing IntelliJ New UI / Darcula `.theme.json`;
  - a catalogue of components with states (hover, pressed, focus, disabled), accessibility roles and keyboard behaviour;
  - API stability rules (what's public, semver);
  - **how plugins build UI across the WASM boundary.** Plugins are WASM components (D-043) and can't hold kit widgets, so the declarative layer (ADR 0003) is the natural fit: a plugin returns view descriptions over WIT and the host diffs them into widgets.
- **Needs an ADR when started.**

### D-062 · Flagship language: Rust, as the first "ecosystem mode" (user, ADR 0004)
- **Decision (Chris):** Rust gets native, JetBrains-grade intelligence first: rust-analyzer embedded in-process via `ra_ap_*`, with intellij-rust's MIT inspections, intentions and refactorings ported onto it.
- **Chris's concept, ecosystem modes:** like Illustrator's workspace dropdown, OxIDE switches **mode** to become an ecosystem-focused IDE. Rust mode is RustRover-like: automatic Cargo sync, Cargo tool window, run configurations. Other modes come later.
- **Implications now:**
  - everything above the platform should be **contribution-based**: registries a mode adds to and removes from (actions, keymap, menus, tool windows, settings pages, project importers, run configuration types). The action registry, keymap and menu bar already work this way;
  - keep them dynamic (add/remove at runtime), not built once at startup.
- **Next:** a Phase 0 exit spike embedding `ra_ap_ide` (load time, completion latency, diagnostics on edit, memory, salsa coexistence). The mode system gets its own ADR when the workbench exists (Phase 1).

### D-063 · rust-analyzer in-process: it works, it's fast, it's big
- **Spike:** `spikes/ra-spike` loads a Cargo workspace through `ra_ap_load-cargo` / `ra_ap_ide` 0.0.358 (all `ra_ap_*` pinned to `=0.0.358`). It measures load, priming, diagnostics, completion and typing, then runs a `core-spike` salsa query in the same process. Test target: this repo (450 crates including wgpu, winit and wasmtime; 15.5k files in the VFS), file `crates/oxide-editor/src/lib.rs` (1230 lines). Proc macros run in the toolchain's proc-macro server, a separate process as in rust-analyzer itself; build-script outputs are not loaded.
- **Results** (16 threads, two or three runs each, ranges shown):

  | | Result |
  |---|---|
  | Workspace load (cargo metadata, sysroot, VFS) | 0.6–1.0 s |
  | Priming all 450 crates in parallel | 3.1 s |
  | Diagnostics (cold) | 49 ms |
  | Diagnostics (warm) | ~1 ms |
  | Completion after `self.` (98 items) | 15 ms cold, 5.8 ms warm |
  | Typing (5 edits): apply | 0.07–0.13 ms (first edit 9–16 ms) |
  | Typing: diagnostics | 5–10 ms (first 33 ms) |
  | Typing: completion | 7.4–14 ms |
  | Resident memory | **3.5–3.6 GB** |

  - Diagnostics are real, with no false errors: two "remove unnecessary else" hints and an inactive `#[cfg(test)]` block. After the edit, the inserted type error is found too.
  - **Without priming,** the first diagnostics take **8.2 s** (on demand, one thread) and memory still reaches 2.6 GB. So priming in parallel at startup (as rust-analyzer does) is right, and most of the memory is the dependency closure itself.
- **Coexistence:** `ra_ap_*` use **salsa 0.28.5, the same crate as our core**, and `cargo tree -d` shows no duplicate. A core-spike query (database of 50 files) ran in 4.7 ms with rust-analyzer's database and a snapshot alive, and rust-analyzer's next query took 1.26 ms. They're separate databases: rust-analyzer's `RootDatabase` is its own type, so our queries can't depend on its queries directly. Bridging is by value, on the analysis thread.
- **Against the budgets:**
  - "an edit never blocks typing" holds if, as planned, analysis runs off the UI thread;
  - "open-file results within a few ms": warm diagnostics ~1 ms, after an edit 5–10 ms, completion 6–14 ms. Roughly a frame or two at 120 Hz;
  - startup: the window is up long before rust-analyzer is ready. Load (~0.7 s) plus priming (~3 s) must run in the background, with the UI showing "indexing" as IntelliJ's dumb mode does.
- **Problems found:**
  1. **Deadlock:** `AnalysisHost::apply_change` waits until every `Analysis` snapshot is dropped. The spike held the one it primed with, so the first edit hung (and an earlier run sat at 0% CPU for 10 minutes). The same rule as our core; CLAUDE.md now says so for both.
  2. **An empty priming scope primes nothing.** Pass `all_crates(db)`.
  3. **Dependency skew:** `ra_ap_hir_def` pins `unicode-ident = 1.0.24` (Unicode 17), but `unicode-properties` resolved to 0.1.5 (Unicode 18), and `ra-ap-rustc_lexer` refuses to compile. Fixed by holding `unicode-properties` at 0.1.4 in `Cargo.lock`. Expect this kind of thing on every `ra_ap` upgrade.
  4. **MSRV:** `ra_ap_*` need Rust **1.98** (the workspace is 1.92). The spike declares its own; Rust-mode crates will track latest stable.
  5. **Build cost:** a clean release build of the `ra_ap_*` tree takes 41 s wall (432 s CPU on 16 cores).
- **Memory is the risk to manage.** IntelliJ users accept GBs, but we should do better. To try:
  - `AnalysisHost::update_lru_capacity`;
  - priming only workspace members and what they actually use;
  - per-query memory (`per_query_memory_usage`);
  - excluding spikes from the analysed workspace;
  - measure on a typical mid-size project, not one that depends on wgpu + wasmtime.
- **Next:** wire this into `editor-spike` on the analysis thread: real rust-analyzer squiggles and completion in our editor, priming in the background with an "indexing" status.

### D-064 · rust-analyzer on a typical project (an Axum service), and why in-process
- **Fixture (Chris's suggestion):** `fixtures/axum-service`. It's a small but realistic todo API: axum 0.8, tokio, serde, tower-http (trace, CORS), tracing, uuid and thiserror; routes, extractors, an error type implementing `IntoResponse`, and shared state. It's its own Cargo workspace, excluded from ours, with a committed `Cargo.lock`; `cargo check` is clean.
- **Results** (three runs each, ranges shown):

  | | Axum service (90 crates, 5.7k files) | OxIDE repo (450 crates, 15.5k files) |
  |---|---|---|
  | Load | 0.39–0.41 s | 0.6–1.0 s |
  | Prime (16 threads) | 1.7 s | 3.1–3.2 s |
  | Diagnostics, cold / warm | 28–30 ms / 0.07 ms | 49–54 ms / ~1 ms |
  | Completion, cold / warm | 17–21 ms / 4.0–4.5 ms | 15–17 ms / 5.8–6.2 ms |
  | Typing: apply / diagnostics | 0.01–0.05 ms / 0.4–2.1 ms (first edit 21 ms) | 0.07–0.13 ms / 5–10 ms |
  | Typing: completion | 5.6–7.9 ms | 7.4–14 ms |
  | Resident memory | **~950 MB** | 3.5–3.6 GB |

  - Completion after `state.`, ranked by `relevance.score()`, gives `list, to_owned, get, create, update, delete`: `AppState`'s own methods first. rust-analyzer returns items unsorted, so our popup must sort by relevance.
  - The memory on a typical service is under 1 GB. The 3.5 GB was this repo's unusually heavy dependencies (wgpu, wasmtime, …).
- **False errors with experimental diagnostics:**
  - with `DiagnosticsConfig::test_sample()` (experimental diagnostics **on**), rust-analyzer reported **8 hard errors** on the axum handlers ("E0277 `Handler<{unknown}, AppState>` is not satisfied", "E0282 type annotations needed") on code that compiles;
  - with rust-analyzer's real default, `diagnostics.experimental.enable = false`, there are none. The edit's deliberate type error is still found;
  - **so we use rust-analyzer's defaults,** and treat experimental diagnostics as opt-in, as rust-analyzer does. (This also explains why rust-analyzer ships with them off.)
- **Why run rust-analyzer in-process rather than as an LSP server (Chris asked):**
  - **Benefits:**
    1. **We get the semantic model itself, not just LSP's fixed requests.** `hir` gives resolved items, types, trait impls and `Semantics` over the syntax tree. IntelliJ-grade refactorings, inspections and structural search (PLAN §2.6, ADR 0004) need this, and LSP can't express it. This is the main reason.
    2. **One source of truth for text.** Edits go straight from our buffer into `apply_change`, with no `didChange` sync, version races or a second VFS. Diagnostics are always for the text we're showing.
    3. **Shared scheduling and cancellation.** It runs on our analysis thread and worker pool, with salsa snapshot cancellation (D-032/D-033). A keystroke cancels stale work immediately instead of sending a `$/cancelRequest` message.
    4. **No serialization.** A 98-item completion list or a file's semantic tokens are Rust values, not JSON. That's small per request but adds up for highlighting and inlay hints on every scroll.
    5. **One process to manage:** a single file watcher and memory budget, no server lifecycle or restarts, and it works offline with no separate install. (Proc macros still run in the toolchain's proc-macro server, as in rust-analyzer.)
  - **Costs:**
    1. **No crash isolation.** A panic inside rust-analyzer can be caught per request (`catch_unwind`; `Cancelled` already is), but a stack overflow or abort kills the IDE.
    2. **Its memory is our memory:** ~1 GB on a typical project.
    3. **API churn:** weekly breaking `ra_ap_*` releases. Upgrades are our job, and users can't pick a rust-analyzer version.
    4. **Rust 1.98 MSRV and a 41 s clean build** for the `ra_ap_*` tree.
  - **Recommendation:** in-process, behind a narrow internal boundary (an "analysis backend" trait used by the editor). If crashes or memory become a problem, the backend can move into an OxIDE helper process speaking our own protocol. That keeps benefits 1, 2 and 4, unlike falling back to plain LSP. LSP stays the route for other languages (PLAN §2.6).

### D-065 · rust-analyzer runs out of process, over LSP; an `ra_ap` helper only if a deep feature needs it (user; supersedes D-064's recommendation)
- **Decision (Chris):** don't embed rust-analyzer. A crash in it must not take down the IDE, and the weekly breaking `ra_ap_*` releases aren't worth absorbing. Run the **stock `rust-analyzer` binary** (the user's rustup component) **over LSP now**. Consider an OxIDE helper process embedding `ra_ap_*` (our own protocol, still crash-isolated) **later, only if a specific deep feature needs rust-analyzer's semantic model** beyond LSP and its extensions.
- **Measured: is a separate process fast enough?** `spikes/lsp-spike` is a minimal LSP client (hand-written JSON-RPC over stdio). It replays `ra-spike`'s scenario on `fixtures/axum-service` with the same settings: priming on, `checkOnSave` off, experimental diagnostics off. rust-analyzer 1.98.0 (2026-08-18), three runs:

  | | In-process (`ra-spike`, `ra_ap` 0.0.358) | Over LSP (`lsp-spike`) |
  |---|---|---|
  | Ready (loaded + primed) | 0.4 s + 1.7 s ≈ 2.1 s | 2.60–2.62 s (spawn + initialize 27 ms) |
  | First diagnostics for the open file | 28–30 ms | 164–167 ms (pull, right after quiescent) |
  | Diagnostics, warm | 0.07 ms | 0.17–0.18 ms (87 B response) |
  | Completion, cold / warm | 17–21 / 4.0–4.5 ms | 28.5–29 / 1.12–1.17 ms (28 items, 11.3 KB JSON) |
  | First edit: completion / diagnostics | 6.9–7.1 / 21 ms | 44–47 / 3.8–4.1 ms |
  | Later edits: completion / diagnostics | 5.6–7.9 / 0.4–2.1 ms | 2.4–3.1 / 0.3–0.4 ms |
  | Sending an edit (full text, ~1.5 KB) | 0.01–0.05 ms (apply) | 0.01 ms |
  | Memory | ~950 MB (in our process) | 1036–1071 MB (rust-analyzer's process) |

- **Conclusion: Chris is right.** For editing, the process boundary costs nothing we can measure. Steady-state completion and diagnostics are *faster* over LSP here.
  - The comparison isn't purely about the boundary: it's a different rust-analyzer build (rustup's 1.98 release vs `ra_ap` 0.0.358 built by us) and a different default config. I didn't investigate why rustup's binary is faster.
  - **Two slower spots:**
    - the **first keystroke after idle**: completion 44–47 ms, against 7 ms in-process. The server applies the change and recomputes before answering; that's 5–6 frames at 120 Hz, once;
    - the **first diagnostics** after the server goes quiescent: 165 ms.

    Neither blocks typing as long as requests are asynchronous (they will be).
- **What this means:**
  - the editor talks to an **"analysis backend" interface**. The first implementation is an LSP client (async, off the UI thread, with cancellation via `$/cancelRequest` and versioned documents), which other languages need anyway (PLAN §2.6);
  - rust-analyzer's LSP extensions (structural search and replace, expand macro, view syntax tree/HIR, runnables, …) are available through the same client;
  - IntelliJ-grade inspections and refactorings beyond what LSP and those extensions offer are deferred. When one needs rust-analyzer's semantic model, we revisit the `ra_ap` helper process (ADR 0004's port of intellij-rust depends on this);
  - `ra-spike` stays as the in-process baseline; `lsp-spike` is the reference client.
- **Revisit:**
  - first-keystroke latency: send `didChange` as incremental edits, and avoid requesting completion on the first keystroke before the server has applied it;
  - memory when several language servers run at once;
  - Windows (pipes, process lifetime).

### D-066 · Investigating "lag when selecting text or moving the caret horizontally" (Chris): not reproduced yet; tooling added
- **Report (Chris):** serious lag when selecting text or moving the caret horizontally.
- **Tooling added:**
  - `OXIDE_BENCH_ACTIONS` / `OXIDE_BENCH_SECS` in `KitWindow`: actions one per frame through the key path, with a per-phase profile;
  - input → present latency in the host (`OXIDE_TRACE_STALLS`);
  - a step-by-step frame trace (`OXIDE_TRACE_FRAMES`);
  - accessibility updates are timed as possible stalls;
  - `editor-spike --bench-drag`.
- **Measured in `editor-spike` (this Mac, 120 Hz):**

  | Path | Result |
  |---|---|
  | One action per frame, 4 s: caret right | frame CPU p99 1.5 ms, max 2.2 ms; layout mean 0.17 ms; paint mean 0.09 ms |
  | Selection right | frame CPU p99 1.3 ms |
  | Caret down | frame CPU p99 2.0 ms |
  | Real key presses via System Events (guarded: frontmost checked before every key), 64 presses, 4 slow plus 60 shift+right at 50/s | input → present p50 0.9, p99 5.8, max 8.9 ms |
  | Drag selection (headless, 300 events) | ~2 µs per event, ~2 µs layout + paint, mean repaint 0.1% |

- **A false lead, corrected:** the first latency numbers (p95 85 ms) counted key **releases**, which draw nothing, so their latency ran until the next caret-blink frame. Only presses count now.
- **Not yet covered:**
  - a physical keyboard's auto-repeat;
  - real mouse drags (not injected, to avoid moving Chris's pointer);
  - other spikes (kit-spike's text fields);
  - long lines that scroll horizontally;
  - stale binaries (run `cargo build --release --workspace` after host changes).
- **Next:** Chris runs the case that lags with `OXIDE_TRACE_STALLS=1 OXIDE_TRACE_FRAMES=1` and shares the output.

### D-067 · The "lag" was a damage bug: moves within a line repainted nothing (supersedes D-066's open question)
- **Bug:** the editor decides what to repaint by comparing a `ViewState` snapshot before and after each event or action. The snapshot held the caret's **line** and the selection's **lines**, not the caret offset or the selection range. So moving the caret within a line, or extending a selection along a line, compared equal and **repainted nothing**:
  - the screen kept the old caret and selection until something else repainted that area, usually the caret-blink timer, up to 500 ms later;
  - several presses' movement appeared at once;
  - vertical moves change the line, so they were fine.

  That's exactly Chris's report: "lag", the caret "eventually" moving, and fewer places than presses.
- **Fix:** `ViewState` also records the exact caret and selection (chars). The rows to repaint were already computed from the lines, so a move within a line now repaints that one row (1.8% of the window).
- **Verified:**
  - `editor-spike --verify-partial` gained 51 steps: a click, 20 × ⇧→, 20 × →, 10 × ←, each one frame. Before the fix those frames repainted **0 rects**, with 220 to 6000+ differing pixels building up; after it, all are pixel-exact;
  - a unit test (`moves_within_a_line_count_as_visible_changes`) guards the snapshot.
- **Why it took a while (honest account):**
  - every timing tool reported a fast frame after each key, because there *was* damage: the status bar's `line:col` label. "A frame was presented quickly" isn't "the right pixels changed";
  - the pixel verifier had no single-character horizontal steps;
  - wrong theories, tested and abandoned (the experiment switches are removed again):
    1. key releases and pointer moves counted as "inputs" made latency look like 85–500 ms;
    2. key auto-repeat throttled by the input method: Chris was tapping, and there were no repeat events at all;
    3. ProMotion idle refresh and present-in-transaction;
  - what found it: Chris's physical-keyboard log (`OXIDE_LOG_ACTIONS`, which now also prints raw key events) showed every press reaching the editor and being **handled**. That moved the search from input to damage, where the verifier showed it at once.
- **Kept from the investigation:**
  - `OXIDE_TRACE_STALLS` (stalls; key-press → present now counts **key presses only**; auto-repeat intervals as delivered);
  - `OXIDE_TRACE_FRAMES`;
  - `OXIDE_BENCH_ACTIONS`;
  - `editor-spike --bench-drag`;
  - raw key logging.
- **Rule:** a widget's change snapshot must contain *everything its drawing depends on*. Verifiers should include the smallest possible steps (one character, one pixel), not just big ones.

### D-068 · The editor's analysis backend: rust-analyzer over LSP via `oxide-lsp`
- **New product crate `oxide-lsp`:**
  - a language-server client that never blocks the UI thread: writer and reader threads, requests return ids, results arrive as `LspEvent`s plus a wake callback;
  - it answers the server's requests, supports `$/cancelRequest`, and decodes diagnostics, completion (lists, `TextEdit`/`InsertReplaceEdit`), progress and rust-analyzer's `serverStatus`;
  - `cargo_root` finds the workspace (it stops at a `[workspace]` manifest).

  How it works: docs/core.md §5.2.
- **`oxide-text`:**
  - `Buffer::track_changes` / `take_changes` record every edit as an LSP change (line, UTF-16 column, before the change), including undo and redo, for **incremental `didChange`**;
  - `utf16_position` / `char_at_utf16` convert positions;
  - a test replays the recorded changes onto the original text, emoji included, and gets the buffer's text.
- **Diagnostics are pulled, not pushed.**
  - With push only, rust-analyzer 1.98 published the initial empty list and then **nothing** after edits: no diagnostics and no status for 15 s, seen in the raw trace (`OXIDE_LSP_TRACE=1`).
  - So we pull (`textDocument/diagnostic`) after each change, on `workspace/diagnostic/refresh`, and once the server is quiescent. Results apply only to the document version they were computed for.
- **`editor-spike` integration** (`src/lsp.rs`):
  - a file inside a Cargo workspace, with `rust-analyzer` on PATH, uses it; otherwise the demo's salsa analysis;
  - completion is requested after identifier characters, `.` and `::`, cancels the previous request, is used only if caret and version still match, and is sorted by `sortText` with signatures as detail;
  - the status bar shows indexing, readiness, error counts and latencies;
  - the Project tool window shows the workspace root;
  - the completion popup code is now shared by both sources (`Completion::present`).
- **Verified:**
  - `oxide-lsp` tests: framing, decoding, URIs, workspace root. End to end against rust-analyzer on `fixtures/axum-service`: ready, completion after `state.` contains `list`/`create`, an incremental edit's type error is diagnosed on the right line, and a cancelled request is never delivered. 5 s; skipped without rust-analyzer;
  - **live**, `editor-spike fixtures/axum-service/src/routes/todos.rs`, typed with guarded System Events keys, results below;
  - the window capture shows the squiggle and the popup;
  - the fixture on disk is untouched.

  | | Result |
  |---|---|
  | Ready | **2.85 s** |
  | `fn oops() -> u32 { "no" }` | "expected u32, found &'static str" on line 45; first check after the edit 59 ms, then 3–4 ms |
  | Completion after `s.` (an `AppState`) | 11 items, `create, delete, get, list, update` first, 10.4 ms |
  | Completion after `cr` | `create`, 8.1 ms |
  | Key press → present throughout | p50 2.4, p99 13 ms |

- **Not yet:**
  - severity styling (warnings draw like errors);
  - hover, go to definition, find usages, rename, formatting;
  - `cargo check` / clippy on save;
  - several open files;
  - restarting a crashed server;
  - completion that needs additional edits (auto-imports) or resolve;
  - using the server's replace range instead of the word before the caret;
  - debouncing pulls while typing fast.

### D-069 · Text weight matches Core Text on macOS: unhinted, dilated 0.125 logical px (revisits D-009; LCD stays with D-016)
- **Measured instead of tuned by eye:**
  - `render-spike`'s new `text-sample` binary renders four lines of JetBrains Mono, Darcula colours, at any size and scale, headless;
  - `tools/coretext-sample.js` (JXA) draws the same lines with AppKit/Core Text;
  - compared by total "ink" (coverage above the background) and per-pixel difference.
- **Finding:** our text had only **0.76–0.85×** Core Text's ink at every size and scale. Partial-coverage edge pixels were similar; native had ~30% more solid pixels and touched ~15% more pixels. So the difference is **stroke thickness, from macOS font-smoothing dilation**, not the blend space.
  - D-009's sRGB-space blending stays.
  - LCD subpixel AA stays with the Windows work (D-016): macOS doesn't use it, and this Retina Mac can't judge it.
- **Sweep:**
  - hinting off is closer (macOS doesn't hint);
  - the dilation that matches is roughly constant in logical px: ~0.25 device px at 2×, ~0.125 at 1×;
  - at 13 pt, where both samples align exactly, the lowest per-pixel difference was at 0.15–0.25 device px (2.08 → 1.56 mean |diff|).

  Elsewhere the per-pixel metric is dominated by sub-pixel layout offsets between the two samples, so ink is the measure used.
- **Decision:** `oxide_render::GlyphRendering`, defaulting per platform.
  - **macOS:** `hint: false, dilate: 0.125` logical px. The dilation becomes `swash::Render::embolden` in physical px and is part of `GlyphKey`, so 1× and 2× windows don't share bitmaps.
  - **Other platforms:** hinted and undilated, until compared with DirectWrite/FreeType the same way.
  - `ShapedLine` records its scale.
- **Result:**

  | Scale | 11 pt | 13 pt | 16 pt | 20 pt |
  |---|---|---|---|---|
  | 2×: before → after | 0.76 → 0.97 | 0.80 → 0.95 | 0.80 → 0.94 | 0.85 → 0.95 |
  | 1×: before → after | 0.80 → 1.04 | 0.82 → 0.93 | 0.79 → 0.92 | 0.76 → 0.88 |

  - Visually, the old / new / Core Text crops at 13 pt 2× show the new weight matching native.
  - No regressions: all `--verify-partial` runs are pixel-exact; `ui-spike --bench-headless` scroll CPU+GPU p50 0.24 / p99 0.53 ms (recorded before: 0.21 / 0.76).
- **Revisit:**
  - a size-dependent dilation if larger sizes (≥ 20 pt at 1×) look light (0.88 there);
  - Windows/Linux with their native renderers, plus LCD (D-016);
  - a light theme (dilation is a weight change, independent of colour).

---

## Plugins (spike 5)

### D-043 · Plugin ABI: WebAssembly components (WIT) on wasmtime
This confirms PLAN §2.12. The interface is `wit/oxide-plugin.wit`, package `oxide:plugin@0.1.0`. Its first world, `inspection`, is the equivalent of an IntelliJ `LocalInspectionTool`:
- exports: `name()`, `inspect(path, text) -> list<problem>`;
- imports: `host.log`.

**Guest side.** Plugins are ordinary Rust crates using `wit-bindgen`, built with `--target wasm32-wasip2`, which produces a component directly with no extra tooling. The example is `plugins/todo-inspection`: 63 KB.

**Host side.** wasmtime 51 with `bindgen!` and `wasmtime-wasi` p2 for std support. Each plugin gets:
- its own `Store`;
- a WASI context with **no filesystem, network or environment access**;
- an epoch deadline.

**Measured on the M4 Max:**

| Measure | Result |
|---|---|
| Startup | compile 37 ms; load precompiled 0.15 ms (cache the serialized artifact keyed by plugin hash + wasmtime version); instantiate 0.3 ms |
| Call overhead | 1.5 µs per small `inspect` (native: 0.26 µs) |
| Throughput on a 3.2 MB file | 11.7 ms vs 3.5 ms native (3.3×), including copying the text into the guest |
| Isolation | an infinite loop is stopped by epoch interruption (10 ms ticks); the host keeps running, and a fresh instance takes 0.1 ms |
| Memory | about 60 KB per live instance |

**Rules that follow:**
1. Plugin calls run on worker threads, never the UI thread.
2. Never reuse an instance after it traps.
3. Use shorter per-call budgets: the spike's 50 ticks fired at about 0.74 s because of sleep granularity. Use a tick count based on the operation.
4. Avoid copying whole files into every plugin. The next API revision should expose **host resources** (WIT `resource`), such as a document or syntax-tree handle the plugin queries, instead of passing `text` by value.

**Why not native dynamic libraries:** Rust has no stable ABI, a crash in a plugin would crash the IDE, and there'd be no sandbox. The 3× compute cost buys isolation, portability (one `.wasm` for every OS and architecture), and the ability to kill stuck plugins.

**Toolchain:** `wasm32-wasip2` is now installed via rustup. wasmtime 51 needs Rust ≥ 1.97, so only `plugin-spike` declares that MSRV; the rest of the workspace stays at 1.92.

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

## Spike 3 results (2026-11-20, M4 Max, 16 threads)

**Workspace:** 2,000 generated files, 1.31M lines, 56 MB, about 51k distinct names, 3,871 unresolved-call diagnostics. Run with `core-spike`.

| Scenario | Result |
|---|---|
| Cold analysis, 1 thread / 16 threads | 138 ms / 87 ms |
| Memory after full analysis | 199 MB RSS (+78 MB for memoized results) |
| Warm re-query, no change | 0.02 ms |
| **Body edit:** set / open-file diagnostics / whole workspace | 0.012 ms / **0.28 ms** / 15.3 ms (only 1 parse + 1 diagnostics executed; the rest is revalidation, D-034) |
| **Rename** (19 caller files): set / whole workspace | 0.057 ms / 27.4 ms (index rebuilt, all resolves re-run, only the 19 callers' diagnostics re-executed) |

**Typing simulation:** 240 edits at 120 Hz, with every 30th edit renaming a symbol.

| Background worker | Edit blocks, p50 / p99 / max | Open-file diagnostics, p50 / p99 | Workspace fresh after last key |
|---|---|---|---|
| None | 0.022 / 1.8 / 2.0 ms | 0.54 / 10.2 ms | n/a |
| Sequential | 0.065 / 1.3 / 1.8 ms | 0.20 / 3.7 ms | 22 ms |
| Parallel (rayon, D-032 fix) | 0.199 / 1.8 / 2.2 ms | 0.22 / 4.4 ms | 18 ms |
| Parallel, before the D-032 fix | 11.7 / 14.1 / 23.1 ms | 0.19 / 4.0 ms | 19 ms |

**Conclusions:**
- salsa delivers what IntelliJ's caches do, with exact invalidation.
- The snapshot and cancellation model keeps write latency low once long loops check for cancellation.
- Tail latencies of a few ms argue for keeping salsa off the UI thread entirely (D-033).

## Phase 1 decisions

### D-070 · Phase 1 order agreed; everything language-specific lives in a selectable **Language Profile** (user; refines D-062)
- **Chris:** the proposed Phase 1 order stands:
  1. workbench shell;
  2. project model and VFS;
  3. editor completeness;
  4. the profile and design-system ADRs;
  5. terminal and Git.

  But Rust must not be integrated in a way that's painful to turn into a focus switcher later. **Rust tooling (automatic Cargo sync, the Cargo tool window, run configurations, …) sits behind a profile that can be selected. TypeScript is the next profile.**
- **What this means for the code, from the start of Phase 1:**
  - the platform crates (`oxide-ui`, `oxide-editor`, `oxide-lsp`, the workbench) **never name a language or tool**;
  - a `LanguageProfile` *contributes* things through registries: actions and menus, tool windows, project importers and sync (e.g. `cargo metadata`), language-server commands per file type, grammars and highlight queries (D-072), run configuration types, settings pages and new-project templates;
  - registries stay dynamic, so switching profile removes one set of contributions and adds another (D-062);
  - the Rust profile is the first implementation and the test of that boundary; TypeScript is the second.
- **Name:** "Language Profile" replaces D-062's "ecosystem mode". The profile ADR (D-062) is written when the workbench exists to shape it.

### D-071 · Linux font discovery uses fontconfig via parley/fontique (user)
- **Chris:** accepted. It's a C library, but it's the system's font configuration on Linux, so using it is how Linux apps find fonts and follow user settings.
- Logged as an approved exception to "pure Rust" alongside GTK menus (D-057).

### D-072 · Syntax highlighting: tree-sitter for syntax, LSP semantic tokens for meaning, user grammars as WASM (user, ADR 0005)
- **Chris's requirements:** IntelliJ-level quality, extensible by users (their own LSP plus highlighting), existing standards first, lean towards Rust, and no hand-written lexers.
- **Decision (Chris):** ADR 0005 option A.
  - **tree-sitter** (the de facto standard) gives incremental syntax trees, colouring by its standard `highlights.scm` queries, and also folding, extend-selection, indentation and outline;
  - **LSP semantic tokens** layer meaning on top;
  - **user grammars load as WASM** (tree-sitter's `wasm` feature, wasmtime), so third parties ship no native code;
  - each Language Profile contributes its grammar, queries and server.
- **Exception to "pure Rust":** the tree-sitter runtime and built-in grammars are C (MIT), confined to the syntax layer (a new `oxide-syntax` crate).
- **First step:** a spike measuring parse and incremental re-parse time, highlight latency per keystroke, memory and WASM-grammar load time, on large Rust and TypeScript files.

### D-073 · Kit groundwork for the workbench: hidden widgets; split views in both directions
- **`WidgetTree::set_hidden`** (`NSView.isHidden`): a hidden widget gets `Display::None` in layout, so it takes no space, and its subtree isn't drawn, hit-tested, put in the key-view loop or exposed to accessibility. Focus inside it is dropped; its area is repainted. Editor tabs use it: one editor per tab, only the selected one shown.
- **`split(tree, parent, leading, trailing, SplitOptions { axis, sized, size, min, max_fraction })`:**
  - horizontal or vertical;
  - either side can be the sized, collapsible pane, so bottom and right tool-window areas work like the left one;
  - the flexible side is wrapped to fill the rest;
  - `set_pane_visible` / `is_pane_visible` animate as before. `split_view` and `set_leading_visible` remain as wrappers.
- **Verified:**
  - unit tests: a hidden subtree takes no space, loses focus, isn't hit or tabbed to and is absent from accessibility; a vertical split sizes, collapses and restores its bottom pane; the existing slide test is unchanged;
  - all `--verify-partial` runs are pixel-exact.

### D-074 · Phase 1 milestone 1a: the workbench frame and the `oxide` app
- **New crates:**
  - `oxide-workbench`: the IDE frame;
  - `oxide-app`: the real `oxide` binary, separate from the spikes.

  How it works: docs/workbench.md.
- **Contribution-based from the start (D-070):** tool windows are `ToolWindow` contributions (id, title, anchor, stripe label, keys, `open`, content builder), and highlighting comes from a `highlighter_for(path)` hook. The workbench names no language; the app contributes only generic tool windows (Project, Problems placeholder).
- **Frame:**
  - left, bottom and right docking areas as nested collapsible splits (D-073);
  - stripes with a button per tool window (bottom ones at the foot of the left stripe; empty stripes hidden);
  - tool-window headers;
  - an IntelliJ-style toggle (show and focus; again while focused hides and returns to the editor);
  - ⌘⇧F12 hides all;
  - View › Tool Windows lists every tool window.
- **Editor area:**
  - a `TabBar` (new kit widget) over one hidden-or-shown `EditorView` per document;
  - ⌘W closes and autosaves; ⌃→/⌃← and ⌘⇧]/⌘⇧[ cycle tabs; ⌘S saves all;
  - re-opening selects the existing tab; duplicate names show their folder.
- **Kit additions:**
  - `TabBar`;
  - `TreeView::on_open` (Enter or double-click on a file; folders still expand);
  - `WidgetTree::detach`;
  - `ActionRegistry::register_owned` (runtime titles);
  - `EditorView::save` is public.
- **Verified:**
  - unit tests: TabBar clicks, close button and two-tab repaint; TreeView opens files and expands folders; workbench tabs open, re-select, cycle, wrap, close (autosaving to disk) and keep exactly one editor shown and focused; tool windows toggle as in IntelliJ, and bottom areas and hide-all work;
  - live: `oxide fixtures/axum-service/src/routes/todos.rs`, with View › Tool Windows › Problems and Project clicked via process-targeted menu clicks (both handled) and the window captured;
  - all `--verify-partial` runs pixel-exact.
- **Next:**
  - 1b: the `LanguageProfile` contract and the Rust profile (detect Cargo, rust-analyzer, Cargo tool window and sync, highlighter);
  - 1c: LSP per open document in the workbench.

### D-075 · Phase 1 milestone 1b: the Language Profile contract and the Rust profile
- **Contract** (`oxide_workbench::profile`):
  - `LanguageProfile { id, name, detect(root), activate(root) -> Contributions }`;
  - `Contributions` holds tool windows, highlighters by extension, language servers (command, settings, `root_for(file)`), actions, and **background tasks**;
  - a `BackgroundTask` is started on the first frame with a `Waker`, works off-thread, and is polled on the UI thread to apply results, report status text and handle its actions.

  The app activates every profile whose `detect` matches and merges their contributions. Dynamic switching (removing contributions) comes with the profile-switcher ADR.
- **`oxide-profile-rust`:**
  - detects `Cargo.toml`;
  - contributes the Rust line highlighter (moved out of `oxide-editor`) and rust-analyzer (rooted by `cargo_root`, moved out of `oxide-lsp`); the workbench starts using the server in 1c;
  - a **Cargo** tool window (right, like RustRover) listing packages and targets;
  - **Cargo sync**: `cargo metadata --no-deps` on a worker thread at start and via *Sync Cargo Project*.

  Syncing when `Cargo.toml` changes needs file watching (milestone 2).
- **The boundary had already slipped twice:** `oxide-lsp::cargo_root` and `oxide-editor::highlight` were language code in platform crates. Both moved, and `oxide-workbench/tests/profile_boundary.rs` now fails if a platform crate's code names a language or tool. It was checked with a planted violation.
- **App:** `oxide DIR FILE…` opens a folder as the project, plus files in tabs.
- **Verified:**
  - unit tests: detection, contributions, `cargo_root` stops at a `[workspace]`, metadata parsing;
  - live: `oxide fixtures/axum-service` with two files. Rust highlighting comes from the profile, and View › Tool Windows › Cargo (a menu click) opens the Cargo tool window with `axum-service 0.1.0` and its `bin` target. The status bar reads "Cargo: 1 package synced (20 ms) · Rust";
  - all verifiers pixel-exact.

### D-076 · Phase 1 milestone 1c: language servers in the workbench; autosave
- **`Analysis` (workbench)** runs the language servers profiles contribute:
  - one per (server, workspace root), started with the first matching document;
  - documents are reconciled each frame (`didOpen` with change tracking, `didClose`);
  - incremental `didChange` and diagnostic pulls per version;
  - completion for the active editor, with cancellation and stale-answer checks;
  - server status in the status bar.

  It's the `editor-spike` glue (D-068), generalised to many documents and to any profile's server. The completion lookup moved from the spike into the workbench.
- **Autosave, as in IntelliJ:** modified files save when a tab closes, when the window loses focus (switching apps) and on quit.
  - New hooks: `View::will_exit` (from winit's `exiting`), and `WindowDelegate::window_focus_changed` / `will_exit`.
  - Found because the live test showed quitting silently discarded edits.
  - **Consequence for testing:** live typing tests must use a temporary copy of a fixture (CLAUDE.md).
- **Verified live** (the real `oxide` app on `fixtures/axum-service`, guarded keys):
  - rust-analyzer ready in 2.9 s;
  - `fn oops() -> u32 { "no" }` underlined;
  - completion after `s.` lists `create, delete, get, list, update` with signatures;
  - the status bar shows "4 problems · rust-analyzer … ready in 2.9 s · Cargo: 1 package synced · Rust";
  - the app was quit before the autosave existed, and the fixture is untouched;
  - save-on-quit was checked separately on a temporary file: the typed text was on disk after Quit.
- **Not yet:**
  - Problems tool window contents (the status bar counts them);
  - semantic tokens and tree-sitter (D-072);
  - go to definition, hover, rename, format;
  - restarting a crashed server;
  - file watching (milestone 2).

### D-077 · tree-sitter highlighting: `oxide-syntax`, background parsing, curated queries (implements ADR 0005 / D-072)
- **Measured first** (release, M4 Max):

  | Rust file | Full parse | Re-parse per keystroke (max) | Highlight 60 rows |
  |---|---|---|---|
  | 1.3k lines | 19.5 ms | 0.2–1.1 ms | 0.26–0.36 ms |
  | 10k lines | 30–34 ms | 0.85–0.92 ms | 0.16–0.28 ms |
  | 100k lines | 171–209 ms | 8.1–8.7 ms | 0.17–0.19 ms |

  Highlighting a screen is cheap enough for the UI thread; parsing a big file isn't.
- **Design:**
  - **`oxide-syntax`** (platform):
    - `Grammar` (a language plus its compiled highlights query);
    - `SyntaxDoc` (parse straight from the rope's chunks, no copy; incremental `edit` returning the changed rows, including `changed_ranges` such as an opened block comment);
    - highlight spans for a row range, by capture name;
  - **`SyntaxService`:** one thread for all documents. It coalesces bursts of edits into one parse and returns cheap `Tree` clones.
  - **`DocSyntax`** (UI side): applies local edits to its tree with `Tree::edit` at once, so positions stay aligned while a parse is in flight. It re-applies newer edits to an older parse and refuses out-of-date ones.
  - **Files ≤ 5,000 lines parse at open** on the UI thread (≤ ~20 ms, once), so they're coloured on the first frame with no flash of plain text; the tree is handed to the service (`adopt`).
  - **The editor pulls colours** for exactly the rows it draws, through a new `LineColors` trait. A first version that pushed spans for "visible rows" from the workbench broke, because before the first layout the editor's frame is empty and only row 0 got colours.
  - **The shaping cache key includes the spans,** and spans shift with inserted or deleted lines, so the line-shift blit stays valid.
  - **One change log, drained once per frame** by the workbench and shared by the language server and the syntax layer. `TextChange` gained byte offsets and points for tree-sitter.
- **Queries: curated per profile; first match wins.**
  - The engine follows tree-sitter-highlight: the first pattern that captures a node wins, and inner nodes win over outer ones.
  - tree-sitter-rust 0.24's own query has a broken ALL_CAPS constant regex (a stray `'`), and its generic `@property` and `@comment` rules come *before* the method-call and doc-comment rules, so under that rule method calls were coloured as fields and doc comments as plain comments. This was seen live.
  - Like Zed and Helix, the Rust profile ships its **own** `queries/highlights.scm`: upstream's, MIT, credited and marked modified, with the regex fixed and the generic rules moved last.
- **Exception scope, clarified:** the tree-sitter runtime is in `oxide-syntax`; each grammar crate (C) is a dependency of its profile crate (`oxide-profile-rust` → `tree-sitter-rust`), not of the platform. This keeps the platform language-free; `oxide-syntax` is now in the boundary test.
- **Theme:** `syntax_theme` maps standard capture names to IntelliJ Darcula colours, with prefix fallback (`function.method.call` → `function`).
- **Verified:**
  - unit tests: captures on real Rust (keywords, functions, types, strings, an escape inside a string wins, comments, constants via `#match?`); an incrementally edited tree highlights identically to a fresh parse (block comment opened, edits with emoji, undo); the service path with in-flight edits; the curated query (fields vs method calls, doc comments, constants); capture-name fallback;
  - `editor-spike --verify-partial`, four new steps using the real grammar through the same pull-and-invalidate path. Opening `/*` in a function re-parses rows 46–669; closing it recolours them back; undo restores. All 0 differing pixels.
  - Those steps first failed (76k–150k pixels): the step moved the caret by calling `buffer.set_caret` directly, which skips the editor's damage. A test bug, found by saving the reference frames too (`OXIDE_VERIFY_PNG_DIR` now writes `-ref.png`). The steps now click, as a user would;
  - live capture of `state.rs` in `oxide` with the correct colours (taken before the screen locked; the post-fix check is headless via `--snapshot`, which shows colours on the first frame).
- **Not yet:**
  - injections (e.g. SQL in strings, doc-comment Markdown);
  - LSP semantic tokens layered on top (ADR 0005);
  - the TypeScript grammar (with that profile);
  - user grammars as WASM;
  - bracket matching, folding and extend-selection from the tree.

### D-078 · Semantic highlighting: LSP semantic tokens over tree-sitter (completes ADR 0005's second layer)
- **What:** language servers' semantic tokens are painted over tree-sitter's colours. tree-sitter colours at once and on every keystroke; the server adds what only analysis knows: functions passed as values (`get(list).post(create)`), an imported function (`use axum::routing::get`), enum variants (`Ok`), type aliases, constants and statics, builtin types, `self`, lifetimes, and unresolved names (red).
- **`oxide-lsp`:**
  - advertises `textDocument.semanticTokens` (full requests, relative format, no overlapping or multiline tokens) and `workspace.semanticTokens.refreshSupport`;
  - reads the legend from `initialize` (`Initialized { semantic_legend }`);
  - `semantic_tokens(uri, version)` returns `LspEvent::SemanticTokens` decoded to absolute (line, UTF-16 column, length, type, modifier bits); the server's refresh request becomes `SemanticTokensRefresh`.
- **Profiles map tokens to captures** (`LanguageServer::semantic_capture`), the same tree-sitter capture names the theme already colours. Servers add their own types (rust-analyzer: `builtinType`, `lifetime`, `selfKeyword`, `unresolvedReference`, …), so the mapping is the profile's, with `profile::standard_semantic_capture` for LSP's standard types. The platform names no language.
- **Override rule:** a token with a capture overrides the grammar; with no theme colour for it, the plain text colour (so a semantic `variable` undoes a grammar's guess). Punctuation and operator types return `None` and keep tree-sitter's colour.
- **Requests:** only once the server is ready, because rust-analyzer before loading would mark every name unresolved and flash red. Then: on open, after each change (cancelling the previous request), on quiescence and on refresh. Results apply only if they are for the version last sent and the buffer has no unsent edits.
- **Edits:** rows an edit touches drop their tokens (tree-sitter's colours show there) and rows below shift. No delta requests: the warm round trip is small (below).
- **Measured** (release, M4 Max, rust-analyzer 1.98, `fixtures/axum-service/src/routes/todos.rs`, 44 lines):
  - first request after loading: 178–184 ms, 201 tokens (rust-analyzer type-checks the file);
  - after an edit: 7.5 ms (three runs).
  - Not yet measured on a large file; `full/delta` is the fallback if big files turn out slow.
- **Host:** `OXIDE_SNAPSHOT_WAIT=secs` runs frames (paint included, since the workbench does per-frame work in `will_draw`) and wakes before a `--snapshot`, so headless captures can show server results. The first attempt only ran `update` and `wake`, and the server didn't start until the final paint.
- **Verified:**
  - unit tests: relative decoding; UTF-16 → byte columns (é, emoji, clamping); tokens without a capture dropped; edits clear touched rows and shift the rest; overlay cutting;
  - end to end against rust-analyzer on the fixture: legend received, and tokens at `router` (function), `Router` (struct), `axum` (namespace), `AppResult` (typeAlias) at the right columns;
  - headless `oxide` snapshot after 25 s: semantic colours on screen as listed above, status "rust-analyzer … ready in 2.8 s";
  - verifiers unchanged and pixel-exact (editor 81, ui 8, kit 12 steps). There is no verifier step yet for a semantic repaint; the repaint goes through the same `rows_rect` invalidation as background parses, which has one.
- **Not yet:**
  - IntelliJ underlines mutable variables (`variable.mutable` is mapped, but the editor has no underline style yet);
  - italic or bold styles (e.g. statics);
  - injections;
  - TypeScript's mapping, which will come with its profile.

### D-079 · Text styles: bold, italic, underline and strikethrough in the editor
- **What:** highlighting can now style text as well as colour it, so the editor follows IntelliJ's conventions:
  - statics in italics;
  - mutable bindings underlined;
  - deprecated items struck through (LSP's standard `deprecated` modifier);
  - Markdown emphasis and headings, for the injections that come next.
- **Renderer:** `SpanStyle` and `TextSystem::shape_line_styled`. Bold and italic are font faces chosen by parley/fontique; synthetic italic (skew) and bold (embolden) are used when a family lacks the face, and both are in the glyph cache key. Underline and strikethrough use the font's own metrics and are drawn as whole-pixel quads by `paint_line`. `shape_line` (colours only) remains for every other caller.
- **Editor:** `LineColors` became `LineStyles` (spans carry a `SpanStyle`). The shaping cache key includes the style flags.
- **Theme:** `syntax_theme::Highlight` has an optional colour. Layers merge with `Highlight::over` instead of replacing, so a colourless style (italic emphasis inside a doc comment) keeps the colour below it. Semantic tokens always carry a colour, because they are the server's word on what the text is.
- **Mapping changes:**
  - `standard_semantic_capture` now uses modifiers: `static` variables and properties map to `constant.static`, `readonly` variables to `constant`;
  - semantic `comment` tokens are dropped, so they don't hide what the grammar and injections colour inside comments;
  - the Rust profile maps `static` to `constant.static`.
- **Verified:**
  - render tests: underline and strikethrough span exactly the styled bytes, sit below and above the baseline, and paint as two quads; italic and bold pick Menlo's real faces (no synthesis);
  - theme test: emphasis over a doc comment keeps its colour;
  - `overlay` merge tests;
  - **editor-spike's verifier now styles text in every step** (italic types, underlined functions, struck-through macros): all 81 steps pixel-exact, including typing, scroll blits and background re-parses. Frames checked visually;
  - headless `oxide` snapshot of a sample file in a temporary copy of the fixture, with rust-analyzer: `HITS` purple italic, `let mut total` and its uses underlined, `old_count` struck through at its definition and call, and the doctest code coloured.
- **Differs from IntelliJ:** rust-analyzer also marks `&mut` bindings as mutable (`items: &mut Vec<_>`, the `item` from `iter_mut()`), so those are underlined too. That matches rust-analyzer in VS Code; IntelliJ's Rust plugin underlined only `mut` bindings. Revisit if it reads as noise.
- **Found on the way:** opening a file whose folder has no `.git` takes the file's folder as the project root, so a `Cargo.toml` one level up doesn't activate the Rust profile (opening the folder works). Profile-agnostic root detection is a project-model task (milestone 2).

### D-080 · Language injections: Markdown in doc comments, Rust in macros
- **What:**
  - doc comments are highlighted as Markdown: emphasis, strong, code spans, links, headings and fenced code blocks by language;
  - macro bodies (`vec![…]`, `println!(…)`, `json!({…})`) are highlighted as Rust;
  - both come from standard `injections.scm` queries.
  - rust-analyzer's semantic tokens still colour doctest code on top (D-078).
- **Engine (`oxide-syntax::inject`):**
  - **Conventions:** tree-sitter's injection conventions (`@injection.content`, `@injection.language` or `#set! injection.language`, `include-children`, `combined`) plus Helix's `include-unnamed-children`. Without the last, Markdown's inline layer never sees `**` or backticks: they are anonymous children of the block grammar's `inline` node, and tree-sitter-highlight excludes all children.
  - **Combined injections** join per run of adjacent rows (one document per doc-comment block, not one per file).
  - **Nesting:** layers nest up to depth 4 (Rust → Markdown → inline Markdown / fenced Rust), each clipped to its parent's ranges.
  - **Language lookup:** grammars are found through a `Languages` lookup the workbench builds from contributions (`GrammarContribution::names`, case-insensitive; lazy `OnceLock` loading, callable from the syntax thread).
- **Keeping it off the typing path** (release, M4 Max; a Rust file of this repo's code repeated; per keystroke inside a doc comment):

  | File | Injected layers | Open: without / with injections | Keystroke (syntax thread): without / with |
  |---|---|---|---|
  | 10k lines | 1,166–1,219 | 34 / 42 ms | 1.0 / 1.0–1.4 ms |
  | 100k lines | 11,501–11,872 | 180–265 / 385–395 ms | 9.7–9.9 / 9.8 ms |

  First version: re-matching the whole file and every layer on each keystroke cost 127 ms at 100k lines. Fixed in three steps:
  1. Re-match only a region: the top-level nodes the edit and the host's `changed_ranges` touch, ±1 row (so a new `///` line joins its block), widened to whole old layers. Layers outside are kept, and clean layers inside keep their trees and nested layers: 30.9 ms.
  2. A quadratic "which spans are new" check replaced by `update` reporting the layers it parsed: 12.2 ms.
  3. **Lazy moves.** The UI thread applied `Tree::edit` to every layer after an edit: 8.2 ms for 11.8k layers, a whole frame at 120 Hz. Layers wholly after an edit now record a byte/point move instead. Highlighting maps through `Injection::delta`, and an edit inside a layer or a re-parse first applies the move as one synthetic edit (`settle`). Shifting all layers now takes 0.05 ms.
  - Highlighting 60 rows with injections: 0.3 ms.
- **Where Markdown lives:** the Rust profile contributes `markdown` (also for `.md` files) and `markdown_inline`, with tree-sitter-md 0.5 (C, MIT, licence alongside the curated query) as a dependency of the profile crate, per D-077's exception scope. Common languages (Markdown, TOML, JSON) need a profile-independent home eventually; revisit with the profile switcher.
- **Curated queries:**
  - Rust injections are upstream's macro rules plus doc comments;
  - Markdown injections are upstream's, with `include-unnamed-children` on inline content, and without the HTML/YAML/TOML injections (no grammars for them yet).
- **Theme:** tree-sitter-md uses nvim's older names (`text.strong`, `text.emphasis`, `text.literal`, `text.uri`, `text.reference`, `text.title`, `punctuation.special`, `string.escape`), mapped beside the `markup.*` ones. Most are styles without a colour: emphasis inside a doc comment stays doc-comment green, in italics.
- **Verified:**
  - unit tests: doc blocks become separate Markdown documents without the `///` markers; strong, code and heading captures; Rust captures inside a macro;
  - edits (making a word bold, opening a code span, typing in a macro) highlight like a fresh parse, and an untouched block keeps its tree;
  - after moving every layer down two rows lazily, an edit inside a moved layer matches a fresh parse;
  - the UI side (`DocSyntax`) with parses in flight: moved layers match at once, everything matches when the parses land, including one parse behind. The first version of that test sent every queued edit with the final text, which looked like a bug; the test was wrong, not the engine;
  - the profile's queries resolve each other by name;
  - editor-spike's verifier now uses the profile's grammars with injections, plus two new steps (type `*very* ` into a doc comment, undo): all 83 steps pixel-exact, and the frame shows the italic;
  - headless `oxide` snapshot of the sample file: bold, italic, code span, underlined link text, link URL, and the fenced doctest coloured.
- **Not yet:**
  - SQL/HTML/regex injections in strings (needs those grammars, and for IntelliJ-style per-string injection, a way to mark strings);
  - default-language fences for rustdoc (unlabelled code blocks are Rust; rust-analyzer's tokens cover them meanwhile);
  - injections in files over 5,000 lines arrive with the first background parse, like everything else.

### D-081 · Search Everywhere, New UI style (user)
- **Chris chose IntelliJ's New UI Search Everywhere:** one popup with tabs (All, Classes, Files, Symbols, Actions), opened on the right tab by:
  - ⇧⇧ (All);
  - ⌘O (Go to Class), ⇧⌘O (Go to File), ⌥⌘O (Go to Symbol);
  - ⇧⌘A (Actions).
  It is the first big piece of milestone 1's navigation; Find Usages and Find in Files will reuse the list.
- **Kit (platform, data-agnostic):**
  - **`SearchPopup`:** tabs, query field and a virtualized sectioned list with badges, match highlights, details and right-aligned hints. It talks to its owner through an outbox (`Query{generation, tab, text}`, `Accept{id}`, `Closed`), and results come back with `set_results(generation, …)`, so slow contributors can add results to the same query later. Stale generations are dropped.
  - **`oxide_ui::fuzzy`:** a matcher in the spirit of IntelliJ's `MinusculeMatcher` (word starts, camel humps, runs, gap costs). I wrote our own rather than use `nucleo-matcher`, whose MPL-2.0 licence would be a licensing decision for Chris.
  - **⇧⇧ detection** in `KitWindow`.
  - **`WindowDelegate::search_everywhere`**, given Find Action's entries already validated. Without a delegate, ⇧⌘A keeps the plain Find Action popup (the spikes).
  - **The Navigate menu.**
- **Workbench (`search.rs`):**
  - **Files:** a background file index plus a matcher thread (latest query only, chunks split across cores).
  - **Classes and Symbols:** `workspace/symbol` on every server, through `Analysis` (new in `oxide-lsp`: `workspace_symbols`, `WorkspaceSymbol`, `uri_to_path`).
  - **Actions:** from Find Action's entries.
  - **Navigation:** `EditorView::go_to(line, column)` puts the caret on a symbol and scrolls it to the top third.
- **Profiles:**
  - **Excluded folders** became a profile contribution (`Contributions::excluded_dirs`; the Rust profile adds `target`). The app keeps `.git`, `.idea` and `node_modules`, and the Project view and search share the list.
  - **rust-analyzer** is set to `workspace.symbol.search.kind = all_symbols`, because by default it returns only types.
- **Measured** (release, M4 Max):
  - **File matching, 100k synthetic paths:**

    | Query | Before tuning | After tuning |
    |---|---|---|
    | `fn12` (name) | 29 ms | 6.9 ms |
    | `file_name_9999` (name) | 27 ms | 6.5 ms |
    | `module_3/fil` (path) | 99 ms | 16 ms |
    | `zzz` (no match) | 15 ms | 1.7 ms |

    The tuning: an allocation-free in-order check before the alignment, flat score tables and ASCII lowercasing halved it; splitting across cores did the rest. All of it runs on the matcher thread.
  - **`workspace/symbol` on the Axum fixture:** 0.2 ms warm, 31 ms for the first query.
- **Found and fixed on the way:**
  - **Wheel scrolling left 16 wrong pixels.** The list rectangle reached the panel's rounded bottom corners, so the blit carried the border along. Found by kit-spike's new steps, and diagnosed by comparing saved reference frames, which kit-spike now writes too (`kit-NN-ref.png`). The list is now inset 4 px.
  - **The selection jumped to an Actions item at the bottom.** Actions arrive first (they're computed synchronously) and the popup kept that selection when classes and files arrived above. It now keeps a selection only once the user has moved it.
  - **Long locations ran over titles** (dependency paths, seen in a snapshot). The title always shows, and the hint is cut from the left so the file and line stay.
  - **Dependency symbols** (`std`, `socket2`) appeared. They're now left out, as in IntelliJ by default.
- **Host:** `OXIDE_SNAPSHOT_INPUT` drives a headless snapshot (menu actions, typed text, `wait:ms`), so the real app can be checked with a language server without sending keystrokes to the desktop.
- **Verified:**
  - unit tests: matcher ranking (word starts, humps, ties, non-ASCII); popup queries, generations, header skipping, wrap and scroll, keeping the selection, accept, cancel; ⇧⇧ timing (two quick clean taps; a slow tap, a held Shift or a key in between cancels); the file index skipping excluded folders; ranking (names vs paths, tie-breaks); an end-to-end Search flow (open on Files, type, results from the threads, Enter → the file); `workspace/symbol` against rust-analyzer (struct and function kinds, locations); URI round trips;
  - **kit-spike's verifier, 13 new steps:** open, results, one-row move, moving to the last visible row, the scroll-by-one, wheel down and up, typing, new results, Tab, wrap-around, Escape. All pixel-exact;
  - **headless `oxide` snapshots with rust-analyzer:** Go to Symbol `todo` (`Todo`, `todos`, `CreateTodo`, `UpdateTodo` with locations); All `st` (Classes, Files, Symbols sections, best result selected); Go to Class `UpdateTodo` then Enter opens `models.rs` with the caret at 20:12.
- **Not yet:**
  - "Include non-project items" (IntelliJ: press the shortcut again);
  - file-type icons (badges are letters);
  - the index doesn't follow file changes (VFS, milestone 2);
  - recent files are the open tabs, not a history;
  - text search (that's Find in Files);
  - the ⇧⇧ timing hasn't been tried by hand yet: its detector is unit-tested, but a live check needs keys sent to the window.

### D-082 · Code navigation: Go to Declaration, Implementation, Type Declaration; Back/Forward
- **What:**
  - **Go to:** ⌘B and ⌘-click (Declaration), ⌥⌘B (Implementation), ⇧⌘B (Type Declaration), through LSP `definition` / `implementation` / `typeDefinition` (location links honoured: they jump to the name, `targetSelectionRange`);
  - **⌘-hover** underlines the word as a link;
  - **several targets** open a chooser (code line plus `file:line`, one per line);
  - **Back / Forward** (⌘[ / ⌘]) keep a history of up to 100 places;
  - all of these are in the Navigate menu.
- **Ordering:** the action only queues the request, and it's sent right after the frame's `didChange`. A request sent from the key handler could reach the server before an edit typed just before it. Results apply only if the editor's version and caret are unchanged.
- **Library sources are read-only** (`Buffer::read_only` guards every editing method, undo and redo included; test). Navigation reaches `~/.cargo/registry` and the toolchain's sources, and the workbench autosaves (D-076): one stray keystroke would otherwise modify a dependency. Verified: text typed after jumping into axum's `json.rs` never reached the buffer, and no registry file contains it.
- **Files outside the project use the project's server.** The first try started a second rust-analyzer for the axum crate, because the profile's `root_for` found axum's own `Cargo.toml` (seen as "Loading proc-macros …axum-0.8.9…" in the status bar). Now `Analysis::project_root` routes outside files to a running server of the same spec and never starts one. That server knows library files: semantic tokens colour axum's doc tests.
- **Found by the verifier, fixed:** releasing ⌘ without moving the mouse left the underline. `KitWindow` now re-sends hover on `ModifiersChanged` (the new steps also needed `WidgetTree::set_modifiers` to simulate ⌘). One of my steps first failed for a test reason: the second hover landed on `⇧⌘A`, not a word.
- **Measured:** `definition` on the fixture: 0.3 ms (rust-analyzer, warm).
- **Verified:**
  - unit tests: location and link decoding; Back/Forward history; read-only buffers;
  - against rust-analyzer: `AppResult` in `todos.rs` resolves to `error.rs`;
  - editor-spike's verifier, three new steps (⌘-hover a word, the next word, release): 86 steps, all pixel-exact;
  - headless snapshots driven by `OXIDE_SNAPSHOT_INPUT`: ⌘B on `AppResult` opens `error.rs` at 25:10; Back returns to `todos.rs` 7:26; ⌘B on axum's `Json` opens `…/axum-0.8.9/src/json.rs` at 97:12, read-only, with one server; ⌥⌘B on `AppError` shows the chooser (definition, derives, `impl IntoResponse`). Duplicate rows for two derives on one line were then merged.
- **Unverified:** ⇧⌘B as IntelliJ's macOS Type Declaration key is from memory; ⌘B, ⌥⌘B and ⌘[/⌘] I'm sure of.
- **Not yet:** "or Usages" (⌘B on a declaration shows usages in IntelliJ; that comes with Find Usages); a pointing-hand cursor over links; the chooser doesn't preview.

### D-083 · Completion done properly: fuzzy ranking, snippets, auto-import, ⌃Space
- **What:**
  - the lookup filters fuzzily (camel humps, word starts) with match highlights, ranks prefix matches first and then the server's order, and selects the server's preselected item;
  - rows have kind badges, label details (`(…)`, `(use std::collections::HashMap)`) and the type on the right;
  - accepting applies the server's own edit (`textEdit`), expands snippets into tab stops, and adds imports;
  - ⌃Space completes on demand.
- **Buffer:**
  - **range markers** (`add_marker`) follow edits like IntelliJ's RangeMarkers: typing at either end of a marker, or into an empty one, grows it; replacing it all leaves it around the replacement;
  - **`apply_edits`** applies several edits as one undo step: a completion and its import undo together.
- **Snippets** (`oxide_editor::snippet`): LSP/TextMate syntax: tab stops, nested placeholders, choices (first option), variables with defaults, escapes; `$0`, or the end, is last. The editor's session keeps the stops as markers and outlines them (current one brighter). Tab and ⇧Tab move between them; Escape, or the caret leaving the stop, ends the session.
- **Auto-import needs resolve.** rust-analyzer offers no auto-import items at all unless the client supports `completionItem/resolve` for `additionalTextEdits`. That was found when `HashM` offered no `HashMap`; the end-to-end test now checks both the item and the resolved `use`. The import edit is applied when it arrives (a few ms), as its own undo step, and only if the text hasn't changed since or the import lies above the completion. It's marked as not-typing, because the popup at first reopened after the import landed.
- **Found by the verifier, fixed:**
  - **The selection wasn't repainted.** Accepting a completion while a selection was on screen left its highlight behind (31,295 pixels): `apply_completion` didn't repaint the old selection's rows. Its rects now include them.
  - **A crash on a stale tree.** A highlight query over a tree one step behind the text sliced the rope mid-character and panicked inside ropey. `oxide_syntax::slice` now clamps to the text and to char boundaries: a stale tree gives wrong colours for a frame, never a crash.
  - **Colours changed outside the reported rows.** A re-parse can change the colours of rows outside tree-sitter's `changed_ranges` (a parent changes kind while its leaves are reused). `EditorView::restyle` now re-pulls the visible rows' styles after a parse and repaints exactly the rows whose styles differ (about 0.3 ms per parse). The workbench's syntax layer uses it.
- **Verified:**
  - unit tests: snippet expansion (stops, nesting, choices, escapes, non-ASCII); markers through edits; batch edits as one undo; a completion with a snippet and an import (placeholder selected, typing into it, Tab to `$0`, one undo); tab stops cycling and Escape;
  - against rust-analyzer: `HashM` offers `HashMap` with `(use std::collections::HashMap)`, and resolving it gives the `use`;
  - editor-spike's verifier, four new steps (complete with a snippet, type into the placeholder, Tab, Escape): all 90 steps pixel-exact, and the frames show the outlined stops;
  - headless `oxide` snapshots in a temporary copy: the `HashM` lookup (badge, highlight, import detail, type); accepting it adds `use std::collections::HashMap;` with the popup closed; `Vec::with_c` accepted gives `with_capacity(capacity)` with the placeholder selected and outlined.
- **Not yet:**
  - a documentation preview beside the lookup (it comes with Quick Documentation's Markdown popup);
  - smart completion (⌃⇧Space);
  - linked (mirrored) tab stops;
  - choices as a popup.

### D-084 · Links only where something resolves; plain comments protected from semantic colours
- **Reported by Chris after a manual test:** ⌘-hover underlined words in comments as links, and comments seemed to have keywords coloured. Hover documentation doing nothing is expected: it isn't built yet (Quick Documentation is next).
- **Links:** the editor underlined any word under ⌘. IntelliJ underlines only what navigates. Now the editor offers the word as a candidate, the workbench sends a `definition` probe (cancelling the previous one), and the underline appears only if it resolves and the mouse is still on that word. The end-to-end test confirms rust-analyzer resolves nothing for a type's name inside a comment.
- **Comments:** I could not reproduce keywords coloured inside comments. A snapshot of every kind (line, block, doc, inner doc, trailing, inside a macro call) is correct, and so is opening a `/*` above code once it settles. One way it could happen: semantic tokens are a step behind an edit, and rows below a newly opened `/*` keep their old tokens until rust-analyzer answers (or keep them longer if that request is cancelled). Plain comment captures are now `protect`ed: no layer above can change them (`Highlight::over`). Doc comments stay open, because doctest code is coloured over them.
- **Still open:** if Chris sees wrongly coloured comments again, the file and text will tell whether it's this or something else.

### D-085 · Hover documentation and Quick Documentation (F1)
- **What:**
  - resting the mouse on a word for 500 ms shows its documentation;
  - F1 (Quick Documentation, also in the View menu) shows it for the caret;
  - the content is rust-analyzer's hover Markdown: module path and declaration as highlighted Rust, a rule, then the docs with emphasis, inline code, links, lists and code samples.
- **Kit `DocPopup`:** Markdown parsed with **pulldown-cmark 0.13** (pure Rust, MIT; added to `oxide-ui` without its HTML feature) into paragraphs, headings, list items, rules and code blocks. Code blocks are coloured by a `CodeStyler` the owner supplies: the workbench's parses the code with the contributed grammar, injections included. The popup caps at 560 × 340 and scrolls beyond that.
- **Renderer:**
  - `TextSystem::shape_block` wraps a paragraph to a width (parley line breaking; one `ShapedLine` holds every line);
  - `SpanStyle::family` switches the font for a span (monospace inline code in proportional prose).
- **Editor:** hover tracking (`hover_request`, `hovered_word`) with a one-cell timed repaint as the 500 ms wake-up (new `EventCx::set_needs_display_in_at`); nothing polls.
- **LSP:** `hover` returns Markdown from `MarkupContent`, `MarkedString` or a list of them.
- **Measured:** hover on the fixture: 12 ms from rust-analyzer.
- **Found by the verifier, fixed:** scrolling a long popup left 192–245 wrong pixels, because the scrolled rect included the rounded corners. It's the same mistake as the search popup in D-081, so it's now a CLAUDE.md drawing rule.
- **Verified:**
  - unit tests: parsing rust-analyzer's hover shape (code blocks styled per line; bold, link and monospace spans; bullets and numbered lists); layout limits; wrapping and span fonts in the renderer; hover timing (not before 500 ms, once per rest, moving within a word keeps it, another word restarts, blank space clears); hover decoding;
  - against rust-analyzer: hover on `AppResult` is a Rust code block declaring it;
  - kit-spike's verifier, five new steps (show, scroll 1 px, scroll 37 px, scroll back, Escape): 30 steps, all pixel-exact;
  - headless `oxide` snapshots with F1 on `AppResult` and on axum's `Router`: highlighted declarations, wrapped prose, italics, monospace inline code, links.
- **Not verified:** mouse hover in a live window. A headless snapshot can't move the mouse; the editor's timing is unit-tested, and the popup path is the same as F1's.
- **Not yet:**
  - Parameter Info (⌘P);
  - docs beside the completion list;
  - following links in the popup;
  - IntelliJ's merged problem-and-docs popup (problems keep their own tooltip).

### D-086 · Hover popups: room to reach them, and links that work
- **Reported by Chris:** moving the mouse to the hover popup closed it (the way there crosses other words), so its links couldn't be used.
- **Grace:** a mouse hover popup now closes only after the mouse has been off both its word and the popup for 300 ms, and never while it's over the popup (`WidgetTree::hovered`). A one-pixel timed repaint wakes the check if the mouse stops moving. Text, caret or scroll changes, Escape and clicks elsewhere still close it at once.
- **Links:** `DocPopup` keeps each link's target and hit-tests clicks: new `ShapedLine::byte_at` for wrapped blocks, from each line's first byte and extent. Clicks go to an `OnLink` callback. The workbench opens `http(s)` links in the browser (`oxide_ui::open_url`: `open`, `xdg-open` or `start`; other schemes are refused) and `file://` links (`#L12`) in the editor.
- **Found on the way:** wrapped text recorded cluster positions for its first line only. A run wrapped over lines has the same run index on each line, and the "already recorded" check skipped the rest. It now resets per line (a render test covers hit testing on a later line).
- **Verified:**
  - unit tests: link parsing; clicking a link reports its target (found by scanning the popup), prose isn't a link; the grace period (crossing another word keeps it, entering the popup stops the clock, away past the grace closes it); typing closes at once; block hit testing;
  - verifiers unchanged and pixel-exact (editor 90, ui 8, kit 30).
- **Not verified live:** the mouse path and a real browser launch; neither can be driven headlessly.
- **Not yet:** a pointing-hand cursor over links (kit has no cursor shapes yet).

### D-087 · ⌘-click identifiers in documentation popups
- **Asked by Chris:** names in a hover popup (`Result`, `AppError` in a signature) should be ⌘-clickable, as in IntelliJ.
- **The problem:** the popup's Markdown isn't a document the server knows, so a name in it has no position to ask about.
- **Considered:** rust-analyzer's `hoverActions` extension lists "Go to" targets with locations. A probe showed it covers some hovers (`state` → `AppState`) but returns nothing for others (a type alias). It's also one server's extension, so it would have to be a profile hook.
- **Chosen (standard LSP, any server):**
  1. When a popup opens, a tagged `definition` lookup gets the hovered item's declaration (`Analysis::lookup`, which works in files never opened: library sources too).
  2. A ⌘-clicked name is found near that declaration: its own line and the signature below it first, then the doc comment above (`find_near`, whole words, within 60 lines above and 30 below).
  3. A `definition` lookup there gives the target, and the workbench jumps (recorded for Back).
  - The hovered name itself goes straight to the declaration. If nothing is found, the status bar says so.
- **Popup:**
  - ⌘ underlines the identifier under the mouse, in code blocks or inside inline code (plain prose words aren't links);
  - a ⌘-click calls `DocPopup::on_word`;
  - the underline repaints only its row (1.9% of the window, down from 18.7% in the first version).
  - New `ShapedLine::line_box` places the underline on wrapped prose.
- **Verified:**
  - unit tests: `find_near` (the declaration's line first, whole words, docs above, missing names);
  - the popup offers exactly the code identifiers (`AppError`, `AppResult`, `Inline`, `Result`, `T`, `pub`, `type`), not prose, and a ⌘-click reports the word;
  - against rust-analyzer: a lookup inside never-opened `error.rs` resolves `AppError` in the alias to its enum;
  - kit-spike's verifier, two new steps (⌘ over an identifier, ⌘ released): 32 steps, all pixel-exact.
- **Not verified live:** the whole ⌘-click round trip in a window (no mouse in headless runs). Each step is tested on its own: the popup's report, `find_near`, and the server lookup.
- **Limits:**
  - a name used only in the body of a long item, far from its declaration, isn't found (signatures and docs are what popups show);
  - `pub` and `type` are offered but resolve to nothing, which leads to a status-bar message.

### D-088 · Popup ⌘-click: also look where the user hovered (macro-made declarations)
- **Reported by Chris:** hovering `StatusCode::NOT_FOUND` and ⌘-clicking `StatusCode` in the popup did nothing (only a status-bar message).
- **Cause (probed against rust-analyzer):** `http` declares its constants inside a macro (`(404, NOT_FOUND, "Not Found");`), so `NOT_FOUND`'s definition has no `StatusCode` within 60 lines. D-087 looked only there.
- **Fix:** a ⌘-clicked name now has a list of places to try, best first, and the next is tried whenever the server finds nothing: the three nearest occurrences around the hovered item's declaration, then the three nearest around where it was hovered in the user's own code. There `StatusCode` sits right next to `NOT_FOUND`.
- **Verified:**
  - a unit test with that exact shape (macro-made declaration; the hovered line, then the import, as the places);
  - against rust-analyzer: `StatusCode` at `StatusCode::NOT_FOUND` in the fixture's `error.rs`, a file never opened, resolves to `http`'s `status.rs`.
  - The live click itself is still unverified headlessly.

### D-089 · A ⌘-click from a popup dismisses it
- **Asked by Chris.** As in IntelliJ, once a ⌘-click in a documentation popup has finished (jumped, or found nothing), the popup closes; so does a `file://` link's jump. Before, it closed only if the jump changed the hovered editor's caret, so a jump into another file left it floating over the new tab. Web links leave it open (the browser takes the focus).
- **Verified:** a unit test (⌘-clicking the hovered name with its declaration known: a jump, and the popup is gone).

### D-090 · Parameter Info, and documentation beside the completion lookup
- **Parameter Info (⌘P, IntelliJ's key):** `textDocument/signatureHelp`, shown above the caret as a `DocPopup`; signatures as inline code, the active parameter in bold. It opens on ⌘P, or when `(` or `,` was just typed (ignoring trailing spaces, since one frame's typing can include them). While open, each edit or caret move asks again with `isRetrigger`. Requests go out only after the frame's `didChange` (asking from `wake` sent positions in text the server didn't have yet), and answers apply only to the same caret and version. **Why above:** the completion lookup goes below, and IntelliJ does the same.
- **Completion documentation:** the selected item's `documentation` (with its `detail` as a code block in the document's language) shows beside the lookup, as IntelliJ's "Show documentation popup in completion" does. It's a passive overlay (`doc_popup::show_passive`): the keys stay with the lookup.
- **New kit placement `Placement::Beside(other)`:** to the right of another overlay, top-aligned with it; else to its left; else below or above it. Overlays lay out in order, so it's placed in the same pass as the overlay it follows (anchoring to the lookup's frame from the workbench put it at the window's corner on the lookup's first frame, when that frame was still empty). It's measured with the larger side's room as its width (floored: sizes round up and must still fit), and its height is capped at the room below the other's top, so it never covers the line being typed. `DocPopup` wraps to that width (240–560 px).
- **Fixed on the way:** in the lookup, a long `(use …)` label detail ran into the right-aligned type; it's now clipped 12 px short of it.
- **Verified:** unit tests (the current parameter is bold; `Beside` placement on both sides with the height cap), the rust-analyzer end-to-end test (signature help on `.route(` gives `method_router` as the active parameter, `self` not listed), and headless snapshots: ⌘P in `Router::new().route("/", ` and `Vec::with_c` completion with `with_capacity`'s docs beside the lookup (wrapped to the left side's room, not covering the line). Verifiers pixel-exact (editor 90, ui 8, kit 32). **Not verified live:** typing with the popups open.

### D-091 · Popups keep clear of the window's edges; documentation scrolls edge to edge
- **Asked by Chris:**
  - **Popups keep 12 px from the window's edges.** `OVERLAY_INSET` applies in kit's overlay layout to every placement, including `Beside`'s room and height cap.
  - **A documentation popup's padding scrolls with its content.** Content clips just inside the border, so it runs to the edges instead of stopping at a fixed inner margin.
  - **Wide examples clip and scroll sideways.** Each code block has its own horizontal offset, moved by a trackpad or ⇧-wheel over it, in whole device pixels. ⌘-click hit-testing and the link underline follow the offset.
- **Blits stay clear of rounded corners** (D-085's rule):
  - A vertical scroll blits only the rows clear of the popup's corners and repaints the two strips level with them, since content now reaches into those rows.
  - A sideways scroll blits only where the block's text is drawn: inside its 2 px inner margin, and clear of its own and the popup's corners.
  - The first version blitted the block's full width. The new kit-spike steps caught it: 61 differing pixels, with glyphs dragged into the margin.
- **Verified:**
  - unit tests: the inset in both overlay placement tests; a wide example scrolls only with the mouse over it, clamps at its end, and hit-tests the scrolled word;
  - kit-spike: four new steps (sideways by 1 px, by 45 px, to the end, back);
  - all verifiers pixel-exact (editor 90, ui 8, kit 36);
  - a headless snapshot: the completion documentation 12 px from the window's left and bottom edges.
- **Not verified live:** real trackpad and ⇧-wheel input. A plain mouse wheel without ⇧ has no sideways delta, and macOS turns ⇧-wheel into one.

### D-092 · Parameter Info after completing a call
- **Found when Chris couldn't get Parameter Info to show.** The usual way to write a call is to accept it from the completion list. Its snippet inserts the parentheses, so no `(` is typed and the auto-trigger never fired. IntelliJ shows Parameter Info after completing a function, and so do we now: an accepted item whose text has a `(` opens it in that editor, asked on the next synced frame like a typed `(`. A call with no arguments gets no signature, so nothing shows.
- **Verified:** headless snapshots of typing `Vec::with_capacity(` (it opens), ⌘P via the action (it opens), and accepting `with_capacity` from the list (nothing before, `capacity: usize` in bold after).
- **Not verified:** the ⌘P keystroke in a live window. Chris had his own `oxide` running, and bringing mine to the front brought his instead (same process name, no bundle), so the check aborted before sending any keys. The keymap binds `cmd+p` only to Parameter Info.

### D-093 · Parameter Info, found by driving the live editor
- **Asked by Chris** ("I still don't see it"). I drove a live window with real keystrokes, and found two bugs and a weak spot:
- **Fast typing never triggered it.** The trigger looked only at the character before the caret, once per synced frame. Typing `insert(0` puts `(` and `0` in the same frame, so the check saw `0`. Headless input and my earlier tests typed `(` last and passed. Now a `(` or `,` anywhere in the text typed since the last look counts (up to 200 chars; more is a paste or a jump).
- **The current parameter barely showed.** It was only bold, and JetBrains Mono's bold at 12.5 px hardly differs from regular. Now the rest of the signature is muted (`TEXT_MUTED`) and the current parameter bright (`#dfe1e5`) and bold, as in IntelliJ's New UI (`DocPopup::signatures`).
- **Completion picked the wrong item.** With `from_utf8` typed, Enter accepted `from_utf8_unchecked`: rust-analyzer's `sortText` ranked it above the exact match. Exactly what was typed now comes first, as in IntelliJ, and is selected over the server's preselected item. The server's order still decides among prefix matches.
- **Verified:**
  - live, typed at normal speed: `names.insert(0` shows `index: usize`, then `, 5` moves the highlight to `element: u8`; ⌘P after Escape reopens it; `from_utf8` plus Enter inserts `from_utf8(vec)` and opens Parameter Info;
  - unit tests for the typed trigger and the completion tiers;
  - verifiers pixel-exact.

### D-094 · Parameter Info is syntax-coloured
- **Asked by Chris.** Signatures are coloured by the document's grammar through the same `CodeStyler` the documentation popups use, so the popup names no language. The current parameter keeps its colours at full strength and is bold. The rest keeps its colours too, faded 55% toward the popup's background, so the current parameter still stands out. Muting everything to grey (D-093) would have lost the colours.
- **The label is parsed on its own** (e.g. `fn insert(&mut self, index: usize, element: u8)`, no body). Error recovery still colours keywords, names and types in the snapshot. A language whose grammar does worse on bare signatures would show plain text there.
- **Verified:** a unit test (spans are split at the parameter's edges, the current one is bold and unfaded, the rest faded, and the spans cover the text without gaps), and a headless snapshot of `names.insert(0, ` with `element: u8` current.
- **Then tested live** with real keystrokes at typing speed. All work:
  - typing `names.insert(0`, then `, 5`;
  - ← back into the first argument;
  - closing the call with `);` (it closes);
  - accepting `from_utf8` from completion (it opens on `vec`);
  - Escape, then ⌘P.

  One fix came out of it: the popup slid right with every argument typed, because it was anchored to the caret. It now keeps its anchor while it stays open on the same line, as IntelliJ's does; a scroll or a new line re-anchors it.

### D-095 · ⌥Enter context actions, and applying edits across files
- **What:** ⌥Enter lists the language server's code actions at the caret (quick fixes first) and applies the chosen one's `WorkspaceEdit`. That edit application is shared code that Rename will use too. The workbench names no language; the key, title and Code menu are IntelliJ's.
- **LSP:** `codeAction` with literal support, `isPreferred`, `disabled`, `data`, and resolve of `edit`, so rust-analyzer computes edits only for the action chosen. Workspace edits use `documentChanges` with versions and the `changes` map, plus `create`. `rename` and `delete` aren't supported yet: such an edit is flagged and refused whole, never applied in part. Bare `Command`s are skipped, since we don't run server commands.
- **All or nothing:** every file is checked before any changes: inside the project, the version the server saw with nothing typed since, not read-only, and it exists.
- **Open files vs closed files:** an open file changes in its editor, as one undo step. Other files change on disk, and rust-analyzer's own file watcher sees that (we don't declare client-side watching, so it watches itself). **Why disk rather than opening tabs:** a Rename across 30 files shouldn't open 30 tabs. The exception is an edit confined to one other file (a generated function): it opens there, as in IntelliJ, so it can be undone and you see the result. **Revisit:** IntelliJ's global undo across files; disk-written files have no undo.
- **Snippets:** we don't declare `experimental.snippetTextEdit`, so edits are plain. rust-analyzer then leaves placeholders such as `-> _`, and the caret doesn't move to a tab stop. **Revisit** with snippet sessions in edits.
- **The menu shows no ⌥↩:** only ⌘ and ⌃ shortcuts become native menu key equivalents, since ⌥ alone types characters. The keymap handles it.
- **Verified:**
  - rust-analyzer end to end: code actions at an unimported `HashMap` in 12 ms, and the resolved import is a versioned edit;
  - decoder unit tests (both forms, create, an unsupported rename, a bare command, disabled);
  - list order and badges; UTF-16 edit application;
  - headless snapshots:
    - ⌥Enter on `HashMap` lists Import and Qualify; Import adds the `use` with no completion reappearing;
    - ⌥Enter on `crate::models::make_thing(1)` offers "Generate make_thing function". Applied, `models.rs` opens with the caret on the new function, and ⌘Z restores it (on disk after autosave).
- **Not verified live** with real keystrokes yet.

### D-096 · Edits away from the caret repaint where they happened; undo isn't typing
- **Found by testing ⌥Enter live with real keystrokes.** The Import fix worked: the list, the `use` line, the caret kept. ⌘Z then appeared to delete `fn demo() {` and keep the import. In fact the text was right but the screen wasn't. The editor's damage assumed every change happens at the caret, so it repainted from the caret's line down and blitted around it. The undo of an edit 20 lines above the caret left those rows showing their old, shifted text. Headless snapshots draw everything, so they can't show this; the partial-redraw verifier can.
- **Fix:** the buffer keeps the range its splices touched since the last look (`Buffer::take_dirty`), mapped into the current text. `invalidate_changes` then:
  - repaints from the first changed line when the line count changes;
  - repaints the changed lines when it doesn't;
  - moves squiggles and syntax spans from there, not from the caret;
  - keeps the one-line blit only when the change really is at the caret.
- **Verifier:** four editor-spike steps: a fix far above the caret (two lines; then the same line count, on screen), each undone. With the old code both undo steps fail (76,200 and 367 differing pixels); with the fix all 94 steps are pixel-exact. Two traps on the way:
  - the first version re-parsed after each step, and the re-parse's repaint hid the bug;
  - inserting a character shifted the spike's stale syntax colours, a false failure.

  Hence no re-parse, and a same-length replacement.
- **Undo isn't typing:** after ⌘Z the completion list popped up, because any version change counted as typing. The buffer now says whether its last change was typing or deleting a character (`Buffer::typed`). Undo, redo, paste and programmatic edits don't count, so they no longer open completion or trigger Parameter Info, and an undo closes an open completion list as in IntelliJ.
- **Verified:** unit tests for both; the verifier steps above; a headless ⌥Enter → Import → undo (the import is gone, no completion). **Not re-verified live:** the screen locked before the re-run. The frontmost-app check stopped the script with no keys sent.

### D-097 · Rename (⇧F6), in place
- **What:** IntelliJ's in-place rename. ⇧F6 (Refactor → Rename…) asks `prepareRename`. If the server says yes, an `InlineEdit` opens exactly over the name in the editor's font, with the name selected. Enter sends `rename` and applies its `WorkspaceEdit` through D-095's code; Escape or a click elsewhere cancels. The server's refusals (nothing renameable here, an invalid name) go to the status bar in its words.
- **Why an overlay rather than editing the buffer:** typing straight into the buffer would mean putting the old name back before asking the server, which leaves extra undo steps and sends the server half-typed versions. The overlay leaves the text alone until Enter, so each file gets one undo step. **Cost:** other occurrences in the same file don't change as you type, as they do in IntelliJ. **Revisit** with a linked-editing session (the snippet machinery has the markers for it).
- **Kit:** `InlineEdit` (a one-line editor in a given font, select-all on open, Enter/Escape callback) and `Placement::At`.
- **Clicking elsewhere cancels.** IntelliJ commits the rename instead. Cancelling is the safer default while this is new.
- **Verified:**
  - rust-analyzer end to end: prepareRename on `router` gives its 6-character range; renaming edits two files (definition and the call in `routes/mod.rs`); a doc comment gives "No references found at position";
  - InlineEdit unit tests: on its anchor, typing replaces the selection, arrows drop it, Escape cancels;
  - headless snapshots:
    - the editor over `LIMIT`; renamed to `MAX_ITEMS` at its definition and both uses;
    - `router` → `todo_routes` across `todos.rs` (in its editor) and `mod.rs` (on disk), "Changed 2 files";
    - ⇧F6 on `use` shows the server's reason.
- **Not verified live** with real keystrokes yet.

### D-098 · Show Usages, and ⌘B on a declaration
- **What:** `Goto::References` (`textDocument/references`, `includeDeclaration: false`, as IntelliJ lists usages). Show Usages (⌥⌘F7, Edit menu) and ⌘B on a declaration use the navigation chooser: one usage jumps, several are listed with their code and `file:line`. **When ⌘B means usages:** the definition comes back as a single location containing the caret, which is IntelliJ's "Declaration or Usages".
- **Order:** this file's usages first, then by path and line. rust-analyzer's order varied between runs.
- **Kit fix:** a popup row's label (and its label detail) is clipped 12 px short of the right-aligned detail. Long lines of code ran into `file:line`.
- **Next:** Find Usages (⌥F7) puts the same results in a tool window grouped by file. That needs a grouped-list widget.
- **Verified:** headless snapshots:
  - ⌘B on `fn fetch` jumps to its only use, `get(fetch)`;
  - ⌥⌘F7 on `AppState` lists 10 usages across `todos.rs`, `mod.rs` and `state.rs`, clipped cleanly.

  Verifiers pixel-exact. **Not verified live.**

### D-099 · Find Usages (⌥F7) in a Find tool window
- **What:** ⌥F7 (Edit menu) asks for references and shows them in the workbench's own **Find** tool window (bottom, ⌘3), grouped by file like IntelliJ's. It has a title with the count, file rows with their counts, and usage rows (line number, the line's code, the usage bold). This file's usages come first and the first is selected; Enter or a double-click navigates, remembered for Back. The code comes from open editors' text, so it may be newer than the disk.
- **Platform pieces:**
  - `ListView` gains styled rows (spans with per-span font and colour, an indent) and `on_activate`, rather than a second list widget; selection, scrolling and damage stay as they were;
  - `WorkbenchHandle::open_at` lets tool-window content navigate;
  - the workbench now contributes tool windows of its own, after the contributed ones.
- **Not yet like IntelliJ's:** no tree (files don't collapse), no preview pane, no grouping by kind (read/write, imports), and no re-run or pin. The title's name is the identifier at the caret, not the server's symbol name.
- **Verified:**
  - a unit test (rows grouped by file, the usage's bytes in trimmed code, the word at the caret);
  - headless snapshots: ⌥F7 on `AppState` gives 14 results in 3 files with the usage bold; moving down 8 and pressing Enter opens `main.rs` at the usage;
  - verifiers pixel-exact.

  **Not verified live.**

### D-100 · Function keys F7–F12 reach the keymap; the session's features tested live
- **Found testing live:** ⌥F7 did nothing. The window received F7, but the key-name table stopped at F6, so the keystroke was never built. ⌥F7 and ⌥⌘F7 worked only from the menu. Headless runs perform actions directly and couldn't catch it. F7–F12 are now named, and a test requires every function key the default keymap binds to come from the real winit key.
- **Tested live** with real keystrokes (temp copy; the frontmost-app check before each key):
  - ⌥Enter → Import, then ⌘Z: the import is gone, the rows repaint correctly, and no completion list appears (D-096's fix);
  - ⇧F6 opens the in-place editor over `LIMIT`; typing `MAX_ITEMS` and Enter renames all three (D-097);
  - ⌥F7 lists the usage in the Find tool window, and Enter goes there (D-099).

### D-101 · Inlay hints
- **What:** rust-analyzer's inlay hints drawn in the editor: types, parameter names, chain types. They're requested for the visible lines ±100, after sync and once the workspace has loaded, again when stale. Answers apply only to the version on screen.
- **How (editor):** a line with hints is drawn as a display line, the buffer line with labels spliced in, shaped once and cached. `inlay::Display` maps buffer to display bytes with three rules:
  - text after a hint is drawn after it;
  - a range ending at a hint ends before it;
  - the caret sits before a type hint and after a parameter-name hint.

  Clicks map back, and a click inside a hint lands where it sits. Hints are held by buffer markers, so they follow typing until fresh ones arrive. Horizontal scrolling counts the widest line's hint text.
- **Why splice into the shaped line rather than add a renderer primitive:** one shaping pass gives exact x positions for everything (caret, selection, squiggles) from the same `x_for_byte`. Nothing in the renderer changed.
- **Buffer markers can now be removed** (`remove_marker`, slots reused). Snippet sessions and completion used to clear *all* markers, which would have wiped the hints' markers.
- **LSP:** `textDocument/inlayHint` (string and part labels, kind, padding) and `workspace/inlayHint/refresh`. **Found:** rust-analyzer refuses a range ending past the document ("Invalid offset"), so the end is clamped to the last position.
- **Verified:**
  - rust-analyzer end to end: 26 hints in 18 ms, including `: Vec<u8>`, `: usize` and `dur:`;
  - unit tests for the display mapping and span splitting;
  - editor-spike: six new steps (hints appear on two rows, the caret steps up to and past one, typing at one, hints gone), each repainting only its rows, pixel-exact (all 100 steps);
  - a headless snapshot of `main.rs` with type, chain and parameter hints;
  - live with real keys: hints show, and typing at `state`'s hint puts the text before `: AppState`.
- **Flaky, unrelated:** in one editor-spike run, "wheel scroll down 7.3 lines" and "click item (accept, close)" showed 113 and 128 differing pixels. They didn't repeat in the next runs, and the second also appears once without these changes (stashed). **Revisit:** find the source.
- **Not done:** hint tooltips and ⌘-click on hint parts, the toggle (IntelliJ's settings), and hints in non-active editors.

### D-102 · Code text on a whole-pixel grid
- **Asked by Chris** ("the `i` looks a different colour"). **Cause:** JetBrains Mono at 13 px advances 7.8 logical px, which is 15.6 device px at 2×. Each character therefore started 0.6 px further across a pixel than the last, and the same letter was rasterized at a different subpixel phase depending on its column, cycling every 5 characters. One-stem letters (`i`, `l`, `!`) show the stem's split between two columns as a change of brightness.
- **Chris chose** option 1 of three. The others were snapping each glyph to whole pixels (uneven spacing) and leaving it.
- **What:** `TextStyle::cell_grid` rounds each cluster's advance to whole device pixels after shaping (`snap_to_grid`). Glyphs and decorations move with their cluster, and carets, selection and hit testing follow from the same clusters. It's on for the editor and for in-place rename (which must match it), off for UI text. At 2× a cell is 16 px (8.0 logical), so lines are 2.6% wider. Double-width characters round on their own.
- **Measured** on a run of `i`s, as the share of each glyph's ink in its brightest column. Before, it cycled 0.289–0.297 with the column; after, every one is 0.297, the crispest of the old phases (the last `i` reads lower in both because the caret is beside it).
- **Not changed:** rasterization and weight (D-069's dilation and unhinted outlines), so `text-sample` against Core Text is unaffected. It uses proportional `cell_grid: false`. Each `i` itself still has a stem spread over about 1.3 px; that's the font's design at this size, not position-dependent any more.
- **Verified:** a unit test (whole-pixel cells, every glyph at the same fraction, within ½ px per character of the font's advances); verifiers pixel-exact (editor 100, ui 8, kit 36); a snapshot showing the rename field still exactly over the name, past an inlay hint.

### D-103 · swash's emboldening thinned the `i`; dilate in the right direction
- **Asked by Chris:** the `i` still looked a different colour after D-102, "almost a different weight". It was. At 16× our `i` had a 1.5 px stem and thin serifs where Core Text's has about 2.5 px. Measured against Core Text on `text-sample`, every other letter had 0.93–0.98× its ink, and the `i` had **0.60×**.
- **Cause:** not antialiasing (we rasterize greyscale masks; LCD AA is still open, D-016) and not position. With dilation off, the `i` matched the others. D-069's 0.125 px dilation goes through swash's `Outline::embolden`, which picks the direction to push edges from `compute_winding`: one shoelace sum over *all* points, contours chained together. For a glyph in two pieces the chaining adds a spurious area. For JetBrains Mono's `i` (dot above stem) the sign comes out backwards, so "embolden" shrank it by the same amount it grows other letters.
- **Fix:** before rendering, scale the outline and compare swash's sum with the real orientation (each contour's signed area, closed on itself, summed, as FreeType's `FT_Outline_Get_Orientation`). Where they disagree, pass a negative strength, which swash's backwards sign turns into growth. Only on atlas misses; rasterization is otherwise unchanged. **Revisit:** report it upstream to swash.
- **Verified:**
  - the `i` is now 1.01× Core Text;
  - a test that dilation grows every printable ASCII glyph of JetBrains Mono (it fails without the fix, on `'i': 18876 → 14326`);
  - whole-sample ink against Core Text is 0.887–1.050× across 11–20 pt at 1× and 2×, against D-069's 0.88–1.04×;
  - verifiers pixel-exact;
  - a 16× snapshot of `info` with the `i` the weight of `n` and `f`.

### D-104 · The Problems tool window shows the active file's problems
- **What:** the app's placeholder Problems panel is replaced by the workbench's own tool window. Like Find (D-099) it needs analysis data, which the app doesn't have. It shows IntelliJ's "File" tab:
  - the active file's errors and warnings, errors first, then by line;
  - each with the message's first line (rust-analyzer adds notes below it) and its position;
  - Enter or a double-click to go there.
- **Not yet:** IntelliJ's "Project Errors" tab. rust-analyzer only reports diagnostics for open files unless asked for the whole workspace, and `cargo check` output isn't parsed yet (milestone 3).
- **Verified:** a unit test (order, hints left out, the empty state) and a headless snapshot (two syntax errors listed, matching the status bar's count).

### D-105 · Workspace state and recent projects saved to disk
- **Chris chose** the app's data folder over an `.oxide/` folder in the project (nothing written into repos; the state doesn't follow a moved folder). He also chose what to remember: open tabs with carets, tool-window layout, recent projects. Window size and position were left out for now.
- **What:**
  - `workspace.json` per project, under a stable FNV-1a hash of its root, with the root stored inside to reject collisions: tabs (path, caret as line and UTF-16 column, scroll), the active tab, and per area the shown tool window's id and the pane's open size;
  - `recent.json`, newest first, at most 20.

  Both are JSON through `serde_json::Value`, so no new dependency. Written atomically, on quit and on switching apps, the same moments as autosave (D-076). Restored before command-line files open. Kit gains `pane_size` / `set_pane_size` for splits.
- **Why JSON and not TOML:** these are machine-written state, not hand-edited settings, and `serde_json` was already in the workbench. User-facing settings (once there's a settings dialog) may want TOML; **revisit then.**
- **Snapshots** neither load nor save unless `OXIDE_STATE_DIR` gives them their own folder (CLAUDE.md), so test runs can't change Chris's state.
- **Verified:** unit tests (round trip, another folder's state rejected, junk ignored, recent list order without repeats); a two-run headless test (run 1 moves the caret to line 21 and opens Problems; run 2, given only the folder, reopens `main.rs` at 21:1 with Problems and Project open). **Not verified live.**

### D-106 · Shared documents: one text, many views
- **Chris chose** shared documents before splits, so a split shows the same file live in both halves as in IntelliJ, rather than "Split and Move" with one view per file.
- **What (`oxide-text`):** `Buffer` is now a view onto shared text. A `Text` behind `Rc<RefCell<…>>` holds:
  - the rope, the one undo/redo history and the version;
  - the change log for language servers and parsers, drained once per document;
  - markers, the read-only flag;
  - a log of splices.

  Each `Buffer` keeps its own selection, goal column, undo-grouping state and dirty range, plus the last splice it has seen. `Buffer::share` makes another view. `catch_up` maps a view's selection through splices made in other views (with the same `follow` rule markers use) and grows its dirty range. Every editing and caret operation catches up first; the log keeps 4,096 splices, and a view further behind clamps. The flags became methods (`version()`, `typed()`, `read_only()` / `set_read_only`), and `rope()` returns a borrow guard.
- **Editor:** `EditorView::share(highlighter)` makes a second view (same styles and diagnostics, its own caret, scroll and hints). `sync_shared` catches up and asks for a repaint after another view's edit; `mark_saved` follows a save made elsewhere; `draw` catches up too.
- **Why Rc<RefCell> rather than splitting the API into document and view types:** it keeps all 313 call sites on one `Buffer` type. A held `rope()` guard can't overlap an edit through the *same* view, since the borrow checker forbids it. Through *another* view it would panic at runtime; the workbench never holds one across frames. **Revisit** if a document is ever needed across threads (it's on the UI thread, D-029).
- **Migration:** mechanical. Scripts applied the compiler's own E0615 and E0308 fixes, then two borrow scopes and two read-only assignments by hand.
- **Verified:** all existing `oxide-text` tests unchanged and passing; a new test of two views (shared text and undo, each caret following the other's edits, one change log, read-only shared); an editor test of a second view's sync and repaint; the full suite and verifiers; a headless app session through completion, ⌥Enter and undo with no borrow panic. **Next (step B):** the workbench serves several views per file (analysis, syntax, autosave), then splits (step C).

### D-107 · Editor splits
- **What:** Split Right / Split Down (Window menu, no default keys as in IntelliJ on macOS), Unsplit, Goto Next Splitter (⌥⇥). Groups sit in one row or column with 1 px borders and share it equally; a new group opens with another view of the current file (D-106), at the same scroll.
- **How the rest of the IDE copes with several views of a file:**
  - the workbench keeps a primary view per file for the language servers and the syntax layer, kept stable while it's open so a server isn't told the file closed and reopened;
  - `Analysis::aliases` maps other views to it for requests, which still use the asking view's caret;
  - diagnostics and inlay hints reach all views; `EditorView::share` copies the current ones;
  - "saved" moved into the shared text, so every view and tab agrees on modified;
  - each frame, views whose text changed elsewhere catch up and repaint, and restyle;
  - an editor catching up at the start of an event repaints rather than dropping the change;
  - "every open document" sites (text for Find Usages and hover links, workspace edits, Problems, state, save-all) cover every group.
- **Why the current group stays `self.editors`:** about 60 call sites keep working unchanged; switching group swaps it in. Tab clicks in any group make that group current.
- **Limits (revisit):** one direction of splitting; drag-resizing groups; moving tabs between groups; the split layout isn't remembered (D-105 keeps the tabs).
- **Verified:**
  - a workbench test: Split Right makes a second view; typing in it shows in the first; one primary plus one alias; opening the file in the other group re-selects its view; closing the right group's only tab removes the group; the edit is saved once and both views read clean;
  - an editor test: a view made later gets the current hints;
  - headless snapshots: Split Right with text typed in the right view showing in both, saved once; Split Down with hints in both; Next Splitter then Close Tab leaves one group;
  - live with real keys: Split Right from the Window menu, typing in one view shows in both, ⌘Z undoes in both;
  - clippy, tests, verifiers pixel-exact.

### D-108 · Islands on a darker shell; collapsing on a spring
- **Asked by Chris:** IntelliJ-style "Islands" instead of hard borders, a darker shell, and collapsing on a spring.
- **What:**
  - `theme::SHELL` (#1b1c1e) for the window, the stripes and the status bar, with no borders;
  - the editor groups and the three tool-window areas are islands: `Panel::island(radius, outside)`, 8 px radius, 6 px of shell between them and above;
  - splits take `SplitOptions::gap` (an empty gap) instead of the 1 px line;
  - `set_pane_visible` slides on the critically damped `Spring` (stiffness 900, about 0.3 s, no overshoot, retargetable mid-way keeping its speed) instead of the 180 ms ease-out. It stops once the size reaches the target to the device pixel, so the spring's sub-pixel tail costs no frames.
- **How content gets rounded corners:** an island draws, over its children (`draw_over`, inside its clip), a ring of the outside colour whose inner edge is the rounded outline. So scrolling content (editor, tree, lists) is clipped to the shape without each widget knowing.
- **Blits:** the old rule kept blits clear of corners widget by widget (D-085). Now kit does it once: `scroll_rect` repaints every island corner square a blit touches, both where corner pixels are taken from and where they'd land (`Widget::island_radius`, `island_corners`). **Verified it's needed:** with the repair off, kit-spike's list scroll inside an island has 268 differing pixels and 50 of editor-spike's 100 steps fail; with it, all are pixel-exact. Both spikes now run inside islands for good.
- **Spring, not ease-out:** a spring from rest gathers speed then settles (the split test checks that shape, no overshoot, whole device px, and a smooth mid-way reversal). **Revisit:** a slightly underdamped spring if a little bounce is wanted; that needs clamping at 0 for a closing pane.
- **Not changed:** the editor and panel colours (Darcula); IntelliJ's Islands theme also changes those, and that belongs with theme import.
- **Verified:** unit tests (split spring); all verifiers pixel-exact with islands; a headless snapshot of the app (Project, editor and Problems islands on the shell). **Not verified live:** the spring's feel.

### D-109 · Animations start with one frame's step; tabs as floating pills
- **Chris's recording** (120 fps) showed the tool-window spring jump. Measured from it, frame by frame, at the editor island's left edge: opening went 96 → 313 px in one frame (217 of 266 px), then crept the rest; closing went 362 → 152 in one frame.
- **Cause:** the host passed each frame "time since the last frame" as `dt`. An animation's first frame comes after idle, so that was seconds, clamped by the spring to 0.1 s, and 0.1 s of a spring with ω = 30 covers 80% of the way. The old eased slide (D-073) had the same flaw at a smaller scale.
- **Fix (host):** when the previous frame wasn't animating, `dt` is at most one display refresh (`refresh_ms`); while animating it's the real time, so a dropped frame doesn't slow it down. It applies to every animation (springs, momentum scrolling, slides).
- **Tabs (asked by Chris):** rounded pills floating free of the bar's edges (inset 5 px, 4 px apart, 6 px radius; the selected one filled, hover fainter), no accent underline, and a plain 1 px border under the bar in the shell colour. The bar takes the island's background. A tab's slot keeps the bar's full height for clicks and repaints.
- **Verified:** tab unit tests; a headless snapshot of three tabs; all tests and verifiers.
- **Not verified live:** Chris's own OxIDE was running. Bringing a second one forward brought his instead (same process name), so I didn't record. The split unit test steps at 1/120 s and checks the spring's shape. Expected now: about 24 px per frame at its fastest across a 266 px pane, over about 0.3 s. **To check:** a new recording, measured the same way.

### D-110 · A collapsing pane takes its gap with it
- **Chris saw a jump** at the end of a tool window's collapse (and the start of its opening): the 6 px island gap (D-108) appeared or vanished all at once as the pane reached zero, after the spring had already slowed to 2 px a frame.
- **Fix:** the spring animates the pane and its divider as one extent. The divider is last to go when closing and first to come when opening (`SplitContainer::set_extent`: divider = min(extent, gap), pane = the rest), so the edge moves continuously. The same holds for the 1 px line of ordinary splits.
- **Verified:** a test that the moves rise to one peak and then only shrink (one pixel of layout rounding allowed), both ways, for a 6 px gap. With the old behaviour it fails on the measured steps …2, 2, 2, **7**; with the fix it passes. Existing split tests and all verifiers pass. **Not verified live** (Chris's window was running).

### D-111 · Transparent title bar, traffic lights inset
- **Asked by Chris:** a transparent window title bar, and the traffic-light variant with a little more space.
- **What:**
  - winit's macOS attributes for a transparent title bar over a full-size content view, with the title text hidden;
  - in `platform::configure_window`, an empty `NSToolbar` in `NSWindowToolbarStyle::UnifiedCompact`. That's AppKit's way to inset the traffic lights further (the plain unified style insets them more still, with a taller bar). The function returns the title bar's height (frame minus `contentLayoutRect`, about 40 px here), which the workbench uses for its title row (the project's name, centred, on the shell). The islands start right below it.
  - It's opt-in per app (`HostOptions::transparent_titlebar`): the OxIDE app sets it, the spikes don't, since their content doesn't keep clear of the traffic lights.
- **Dependencies:** `objc2` 0.6 and `objc2-app-kit` 0.3.2 (window, view, toolbar), the versions muda already brings in (platform bindings, allowed by the rules), and `raw-window-handle` 0.6 to reach the `NSView`.
- **Verified:** a live window captured: the shell runs to the top edge, the lights are inset, the name is centred. All tests and verifiers pass. **Not verified:** dragging by the title bar and double-click to zoom (no mouse tests); a capture after making it opt-in (the screen locked; the code path is unchanged).

### D-112 · Icons, and an IntelliJ-like Project view
- **Asked by Chris:** icons and nice, very IntelliJ-like formatting in the tree view.
- **Icons in the renderer:** `oxide_render::Icon` (SVG parsed once) and `TextSystem::paint_icon`. Each icon is rasterized at its exact device size, un-premultiplied into the color atlas, and drawn as a color sprite (no new primitive; `rendering.md` §4.1). **New dependency:** `resvg` 0.50 (Apache-2.0 OR MIT; brings `usvg` and `tiny-skia`, BSD-3), pure Rust, default features off (no fonts or raster images). PLAN §2.7 named resvg for icons.
- **The icons are IntelliJ's own New UI ("expui") dark icons:**
  - platform generics from intellij-community (Apache-2.0): folder, chevrons, text, unknown, JSON, Markdown, TOML, YAML, XML, HTML, CSS, script, shell, image, archive, config, EditorConfig;
  - from the archived intellij-rust plugin (MIT): the Rust file, `Cargo.toml` and `Cargo.lock` icons, contributed by the Rust profile, since platform crates name no language.

  Each set keeps its licence (and IntelliJ's NOTICE) beside it, with a README noting the one modification: files renamed to drop `_dark`.
- **Profiles contribute file icons** (`Contributions::file_icons`: exact names, then extensions); the platform falls back by extension (`oxide_ui::icons::for_file`).
- **Tree look (New UI):**
  - 24 px rows; chevron icons instead of ▸/▾, only for folders with children;
  - icon, then name;
  - a rounded selection inset 4 px (#2E436E focused, #43454A unfocused);
  - the root's name in bold with its path after it (`~/…`) in secondary text;
  - `theme::UI_TEXT` (#DFE1E5) and `UI_TEXT_SECONDARY`, neutral like IntelliJ's UI text, rather than the editor's blue-grey. They're used by the tree for now.
- **Not yet:** excluded folders shown in IntelliJ's orange (we leave them out of the scan), VCS colours on names, scroll-from-source, the panel colours of the Islands theme.
- **Verified:** unit tests (rasterizing un-premultiplied, one raster per device size; every icon parses; extensions map); headless snapshots of the Project view; all tests and verifiers (ui-spike drives the tree) pixel-exact.

### D-113 · Darker panels
- **Asked by Chris.** `theme::PANEL` goes from Darcula's #3C3F41 to IntelliJ New UI dark's #2B2D30. That covers the tool-window islands, trees and lists, popups (completion, Search Everywhere, Find Action) and the editor's diagnostic tooltip, all from the one constant. The shell (#1B1C1E) stays darker than the panels. The editor (#2B2B2B) and its syntax colours are unchanged.
- **Verified:** a headless snapshot (Project and Problems islands); all tests and verifiers.

### D-114 · Performance budgets re-measured after milestone 1
- **Why:** nothing had been measured since the language features, splits, islands and icons landed. All runs on this Mac at 120 Hz, windowed unless noted, with Chris's own OxIDE running in the background.
- **Slide soak** (`editor-spike --bench-slide 15`: 100k-line scroll every frame, the Project window sliding on the spring every 0.75 s; three runs):

  | Run | Frames | Dropped | Max interval | CPU mean | CPU p99 | CPU max |
  |---|---|---|---|---|---|---|
  | 1 | 1797 | 3 | 16.8 ms | 0.30 | 0.44 | 0.50 ms |
  | 2 | 1796 | 3 | 24.6 ms | 0.30 | 0.45 | 0.52 ms |
  | 3 | 1793 | 7 | 16.7 ms | 0.31 | 0.45 | 0.72 ms |

  CPU p99 is down from D-060's ~1.5 ms. **Drops are up** (3–7 per 15 s against 1–2 per 30 s). `OXIDE_TRACE_FRAMES` shows the same cause as D-060: each dropped frame's own work takes under 0.5 ms and the whole 16 ms is spent in `present` waiting for a drawable. The background app and the extra windows may add to it. D-060's revisit (`CADisplayLink` pacing, drawable count) still stands.
- **The real app** (`OXIDE_BENCH_ACTIONS`, 5 s each, on `main.rs`): caret right/left, down/up and shift-right each have frame CPU p99 0.56–0.79 ms, max 1.3 ms. The workbench's per-frame work (`will_draw`: language-server sync, syntax, split sync) averages 0.05 ms, its one 16 ms max being the first frame. 1–4 drops per 5 s, all of the drawable kind.
- **Idle:** 0.30% CPU over 20 s after rust-analyzer settled (budget ~0.7% with a blinking caret; the window may have been behind another).
- **Startup:** a headless snapshot (process start through project scan, profiles, opening the file, first parse, layout and first frame, then the PNG) takes 0.23–0.28 s on the fixture and on OxIDE's own repo. A shown window adds macOS's activation (D-060: ~0.25 s). Within the 1 s budget.
- **Verdict:** CPU budgets hold with a wide margin; the open item is compositor drawable waits, not our work.

### D-115 · Find and replace in the file
- **What:** IntelliJ's find bar, ⌘F / ⌘R / ⌘G / ⇧⌘G (and F3 / ⇧F3), in the Edit menu (`docs/workbench.md`).
- **Matching:** the `regex` crate (already in the tree; pure Rust, MIT/Apache) on the whole text. Plain text is escaped; whole words are `\b(?:…)\b`; case-insensitive unless Match Case. Byte matches map to chars in one forward walk, at most 10,000 matches. It re-searches when the query, the text version or the editor changes. **Revisit** with incremental search (matches as markers, re-searching only edited lines) if large files make it slow: it's one regex pass over the text per edit while the bar is open.
- **The bar is imperative**, not `kit::view` (ADR 0003's default for forms): its container takes Enter (next), ⇧Enter (previous; the same action, told apart by the Shift modifier, so the editor's keymap stays as it is) and Escape from the text fields through the responder chain.
- **Editor:** `set_search` highlights matches under the text (green, IntelliJ's); `select_range` selects the current match and scrolls it into view.
- **Not yet like IntelliJ:** option toggles are checkboxes, not icon buttons in the field; no red field for no results; the current match is shown by the selection only; no search history; no "in selection" scope. Find in Files (⌘⇧F) is next.
- **Verified:** unit tests (plain, case, whole word, regex, `$1` replacement, a bad pattern; typing selects the first match, next and previous wrap, Escape closes and clears; Replace then Replace All, the latter one undo step); a headless snapshot (6 matches of `state`, "3/6" after two Find Next); all tests and verifiers.

### D-116 · Find in Files
- **What:** ⇧⌘F (IntelliJ's `FindInPath`), in the Edit menu (`docs/workbench.md`). A popup with the find bar's options; results go to the Find tool window, grouped by file, reusing Find Usages' list.
- **Searching:** a plain scan on a background thread over Search Everywhere's file list (so the same excluded folders), with open editors' text in place of what's on disk; line-by-line `regex` (`find::Query`), at most 5,000 matches, files over 2 MB and non-UTF-8 files skipped. Each new query cancels the last (an `AtomicBool`); results arrive in batches of 200 through a channel and a wake. No full-text index: on the fixture a search takes a few ms. **Revisit** with an index (`tantivy` or a trigram index, PLAN §2.5) when a large project makes a scan slow.
- **Not yet like IntelliJ:** no preview pane in the popup (results are in the tool window instead); no file mask, directory or scope filters; no Replace in Files; regex matches don't span lines.
- **Verified:** a unit test (files and unsaved open text searched in the background; cancellation isn't tested); a headless snapshot on the fixture: "AppState" shows "13 matches in 4 files" in the popup, Enter closes it and focuses the Find tool window, which lists the matches with the term highlighted; the keymap test now expects ⇧⌘F; all tests, clippy and the three verifiers.

### D-117 · Watching the project on disk
- **What:** milestone 2's first step. Changes from other apps reach the Project view, the file index (Search Everywhere, Find in Files), open editors and profiles (`docs/workbench.md`, "Changes on disk").
- **`notify` 9** (CC0-1.0; `notify-types` MIT/Apache-2.0): FSEvents through `objc2-core-services` on macOS, inotify on Linux, ReadDirectoryChangesW on Windows. These are platform bindings, not a C library (D-003). One recursive watch on the project root. Events are debounced on a thread (100 ms of quiet), excluded folders are filtered there, and rescans (tree and file list) run there too. The UI thread only swaps results in. Idle cost: two threads blocked on channels.
- **Rescan, not patch:** any create, remove, rename, unknown kind or lost events rescans the whole tree and file list (off the UI thread). That's simple and always right; FSEvents' event kinds are imprecise anyway. **Revisit** if rescans of a very large project get slow: patch the affected folders instead.
- **Reloading:** a clean document reloads as one minimal edit (common prefix and suffix), keeping carets and undo, as IntelliJ does. To tell our own saves from external writes, the shared text keeps a hash of what was last saved or loaded (`Buffer::saved_hash`; SipHash over the rope's chunks, computed on save and load). Comparing modification times would race with typing after a save.
- **Not yet like IntelliJ:** a document with unsaved edits keeps them, and the status bar says the file changed; IntelliJ asks (File Cache Conflict) and offers a diff. A deleted file's tab stays open (IntelliJ closes it). Nothing outside the project root is watched.
- **Language servers:** nothing sent. We don't offer `didChangeWatchedFiles` registration, so rust-analyzer uses its own watcher (including reloading the workspace when a manifest changes).
- **Profiles:** `BackgroundTask::files_changed`. Cargo syncs again when any `Cargo.toml` changes. It ignores `Cargo.lock`, which a sync may write itself, which would loop.
- **Verified:**
  - unit tests: `splice` (including multi-byte text), excluded paths, a real watch seeing a new file and rescanning while ignoring `target`, `set_tree` keeping expansion and selection, and `saved_hash` across rope chunks;
  - a workbench test: a clean document reloads with its caret moved along; our own save followed by more typing is not reported; an external change with unsaved edits keeps them and reports it;
  - headless snapshots of the temporary fixture copy: rewriting `main.rs` from another process showed in the open editor (no modified dot), a new root file appeared in the Project view, and bumping `Cargo.toml`'s version re-synced the Cargo tool window (0.9.9);
  - all tests, clippy and the three verifiers.

### D-118 · Background tasks indicator (user)
- **What:** Chris asked for RustRover's background tasks preview: running long tasks at the bottom, which can be opened to see them all. A status-bar indicator (first task, "+N", progress bar), a popup listing each task with its bar and detail, and Window ▸ Show Background Tasks (`docs/workbench.md`).
- **Model:** a `TaskProgress { title, detail, fraction: Option<f32> }` list, gathered each frame from its sources: the file index, language servers (start-up plus every work-done progress token; `LspEvent::Progress` now carries its token), and profiles (`BackgroundTask::progress`; Cargo sync). The list is compared with what's shown, so steady tasks cost nothing to draw. The server's status-bar text no longer repeats its progress.
- **Indeterminate bars** animate with timed rect redraws (about 30 fps, only the bar's rect, only while shown), within the energy rules (no polling; idle is untouched, since the indicator hides when nothing runs).
- **Linger:** rust-analyzer ends one progress just before starting the next; without a delay the indicator and an open popup flickered shut between phases (seen in the first snapshot: the popup closed itself). The indicator now stays 500 ms after the last task ends, using a timed redraw to come back and hide.
- **Not yet like RustRover:** no cancel (×) per task (LSP's `window/workDoneProgress/cancel` and stopping a sync); no pause; the popup doesn't scroll if very many tasks run.
- **Verified:** a unit test (shows and hides with tasks, a click opens and a second closes, the popup follows the tasks, the linger); headless snapshots on the fixture: "rust-analyzer: Roots Scanned +1" with a bar at 0.3 s, an indeterminate "Building CrateGraph" at 0.8 s, and the popup with "rust-analyzer: Indexing", its bar and "4/90 (core) · 4%"; all tests, clippy and the three verifiers.

### D-119 · One colour for the editor and panels; lighter chrome (user)
- **What:** Chris asked for a slightly lighter window chrome, and for the editor, gutter and panels all to take the shell's old colour. Supersedes the colours in D-108 and D-113.
- **Values:**
  - `BG` = `PANEL` = `GUTTER` = #1b1c1e;
  - `SHELL` = #26282b (my pick for "a little lighter");
  - `CURRENT_LINE` = #232428, re-tuned so it's still faint on the darker editor;
  - the in-place rename field follows `BG`.
- **Popups keep the old panel colour,** as a new `theme::POPUP` (#2b2d30): popups, Search Everywhere, Find Action, documentation popups and the editor's floating message. The Project view's speed-search field uses it too. Otherwise popups would sink into the panels they float over.
- **Revisit** with theme import (`.theme.json`, PLAN §2.7); the values are one-line changes in `oxide_ui::theme`.
- **Verified:** headless snapshots (the editor, the Project and Cargo tool windows, and Search Everywhere over the editor); all tests, clippy and the three verifiers.

### D-120 · Icons on the tool window stripes (user)
- **What:** Chris asked for icons on every rail button. `ToolWindow::icon` (an `Option<Icon>`; the text label stays as the fallback), drawn by `StripeButton` at the icon's own size, centred and snapped to device pixels.
- **Icons:**
  - IntelliJ CE's New UI `toolwindows/project`, `problems` and `find`, the 20×20 dark variants (Apache-2.0, in `oxide-ui/icons` with the existing NOTICE);
  - the Cargo tool window: intellij-rust's `icons/expui/toolWindow` (MIT), the icon its `plugin.xml` gave the Cargo tool window. It's only 16×16, so it's drawn at 16, centred (I haven't checked whether IntelliJ scales such icons up to 20).
- **Verified:** a headless snapshot (all four buttons, with Cargo selected); all tests, clippy and the three verifiers.

### D-121 · Tool windows that can't take focus close again; stripe clicks hide
- **Bug (Chris):** the Cargo tool window couldn't be dismissed. The toggle followed IntelliJ's keyboard rule: a shown tool window that isn't focused gets focused, and only a focused one hides. Cargo's content (labels) has nothing focusable, so every toggle showed it again.
- **Fix:**
  - a shown tool window with nothing focusable hides on toggle;
  - a click on a stripe button hides a shown tool window whether or not it's focused, as in IntelliJ (the button sets a flag the toggle reads). Keys and the menu keep the focus-first rule.
- **Verified:** the toggle test now also covers a stripe click on an unfocused, shown tool window; a headless snapshot toggling Cargo twice leaves it closed; all tests, clippy and the three verifiers. There's no unit test for a tool window with nothing focusable (the test bench's tool windows hold text fields).

### D-122 · Revealing the caret counts inlay hints
- **Bug (Chris):** moving the caret horizontally didn't scroll the editor to keep it in view. `reveal_caret` placed the caret at its buffer column times the cell width, ignoring inlay hints (D-101) before it on the line. On Rust code most lines with a `let` carry a type hint, so the caret could sit up to a hint's width past the right edge while the editor thought it was visible.
- **Not the cause:** a tool window opening beside the editor (Chris's guess; my repro had Cargo open too). The editor's bounds shrink with its pane (761 → 748 px as the spring settled), and on lines without hints the caret is revealed correctly with Cargo open.
- **Fix:** `reveal_caret` uses the caret's display column (`display_col`, now shared with `char_rect`): the hints before it count, as they're drawn.
- **Still open:** hints that arrive after the caret moved can push it out of view without a scroll (IntelliJ doesn't re-scroll for them either, as far as I know).
- **Verified:**
  - a unit test (a 30-char hint pushes the line end past the edge; Move to Line End scrolls it into view), which fails without the fix;
  - a test moving right along a 300-char line;
  - headless snapshots with Cargo open: the end of a line with a `TcpListener` hint scrolls into view; moving right along a hint-free line stays in view;
  - all tests, clippy and the three verifiers.

### D-123 · Language Services popup with Restart (user)
- **What:** Chris asked for a status-bar button, next to the background tasks one, whose popup can restart a language server when something goes wrong. A `{}` button with a state dot, a popup per server (name and version, state, project, **Restart**), and Window ▸ Show Language Services / Restart Language Servers (`docs/workbench.md`).
- **The status bar's server text is gone** ("rust-analyzer 1.98.0 (…) ready in 2.8 s"): the dot and the popup carry it, and the background tasks indicator shows progress. This follows IntelliJ's compact status-bar widgets.
- **Restart:**
  - the UI thread never waits: the old `LspClient` is dropped on a thread, because its `Drop` waits up to 500 ms for the process to exit;
  - the new client replaces it in the same server slot, so documents keep their server index; their `Doc` entries are dropped, so the next `sync` re-opens them with current text;
  - requests in flight to the old server are dropped (the new client numbers requests from 1 again, so an old id could match a new answer).
  
  Diagnostics, tokens and hints already shown stay until the new server answers.
- **Not yet:** no stop without restart; no server log viewer; restart doesn't pick up a changed profile or settings (it reuses the spec).
- **Verified:**
  - unit test: the dot shows the worst state; the popup toggles; a Restart is reported once;
  - headless snapshots: the popup with "Ready (loaded in 2.7 s)"; 1 s after a restart, the amber "Fetching cargo metadata" state and the tasks indicator beside the button; ready again 6 s later;
  - an LSP trace: old server `shutdown`/`exit`, new `initialize`, `didOpen` of the open file, diagnostics pulled;
  - no rust-analyzer processes left over from the runs;
  - all tests, clippy and the three verifiers.

### D-124 · Reformat Code (⌥⌘L)
- **What:** IntelliJ's `ReformatCode`: ⌥⌘L and Code ▸ Reformat Code, through LSP `textDocument/formatting` (rustfmt via rust-analyzer). Not on save: Chris chose ⌥⌘L only.
- **Selection:** range formatting first. If that fails (rust-analyzer only supports it with nightly rustfmt), the whole file, as IntelliJ falls back to. The server's capabilities aren't stored yet, so the fallback works through the failed request.
- **Applying:** results apply only to the version they were asked for ("The file changed; reformat again" otherwise), as one undo step, with the caret held by a marker.
- **Verified:** a headless snapshot of the temporary fixture copy with `main.rs` unformatted (`mod error;    mod   models;`, `let   state=AppState::new( ) ;`). After ⌥⌘L the editor showed rustfmt's output, with `mod`s sorted and the `let` fixed. All tests, clippy and the three verifiers. No unit test: the path needs a server.

### D-125 · Clippy on save
- **What (Chris's choices):** `cargo clippy` after every save, autosaves included, through rust-analyzer's check (`checkOnSave: true`, `check.command: "clippy"` in the Rust profile). Lints show as squiggles and in the Problems view, merged with rust-analyzer's own diagnostics.
- **We never sent `didSave`,** though we advertised it, so check-on-save couldn't have worked before. Saves are now detected by the shared text's saved hash changing (D-117), each frame and straight after the app-switch autosave.
- **Positions:** check results are for the file as saved, but the text may have changed by the time they arrive (Clippy takes seconds). `Buffer::mark_saved` keeps the saved text (a rope clone, cheap) and the splice number. Results are placed in that text, mapped through the splice log to now (`Buffer::map_from`; dropped if the log no longer reaches back), and held as buffer markers. The first try snapshotted the text when sending `didSave`, which is after any edits made in the same frame: a line typed right after saving left the squiggle a line too high. Snapshotting in `mark_saved` fixed it.
- **Merging:** pulled (native) and pushed (check) results are kept apart (`LspEvent::Diagnostics::pulled`) and shown together; a check result identical to a native one (range and message) shows once.
- **Not yet:** results for files that aren't open (a project-wide Problems view); RustRover's choice of check per profile; cancelling a check from the tasks popup.
- **Verified:**
  - unit tests: `map_from` across edits; LSP positions in the saved text with multi-byte characters;
  - LSP traces on a fresh fixture copy with a `v.len() == 0`: `didSave` sent, Clippy's `len_zero` pushed back;
  - headless snapshots: the squiggle on `v.len() == 0`; with a line inserted right after saving, the squiggle on the moved line (25, not 24);
  - all tests, clippy and the three verifiers.

### D-126 · File Cache Conflict dialog; modal dialogs in the kit; deleted files' tabs close
- **What (Chris's choice: a modal dialog, like IntelliJ):** when a file with unsaved edits changes on disk, "File Cache Conflict: Changes have been made to 'main.rs' in memory and on disk", with **Load File System Changes** / **Keep Memory Changes**. This replaces D-117's status message. Conflicts queue and are asked one at a time, each re-checked first (it may have been saved or reloaded meanwhile).
- **Default:** Keep Memory Changes is the default (Enter) and the Escape choice, because it never loses typing. I'm not sure which default IntelliJ uses. No Show Diff yet (no diff viewer).
- **Kit: modal dialogs.** `Dialog` plus `Placement::Fill` (an overlay sized to the window each layout). Being window-sized, it takes every click (the scrim). It swallows every action but its own, so the responder chain never reaches the window's delegate (menu items and shortcuts do nothing behind it). A real `NSAlert`-style sheet can come with native dialogs later; this one is drawn like everything else.
- **Kit fix:** `Button` ignored its padding. Layout takes a measured size as the outer size, so buttons were exactly as wide as their titles: the find bar's Replace buttons, the Language Services popup, and this dialog. `Button::measure` now adds its side padding.
- **Deleted files:** a clean tab closes when its file is deleted (IntelliJ does too); one with unsaved edits stays, so nothing is lost.
- **Verified:**
  - unit tests: the dialog (fills the window; Enter presses the default; Tab then Enter the other; Escape cancels; other actions swallowed; a click outside hits the scrim); the workbench (an external change with unsaved edits opens the dialog; Escape keeps the edits; Load replaces the text and leaves it clean; a deleted file's tab closes);
  - headless snapshots on a fresh fixture copy: the dialog over the dimmed window after another process changed `main.rs` while "zz" was typed; Tab and Enter loaded the external text (no "zz", no modified dot); `NOTES.md`'s tab closed when it was deleted (shown open before);
  - all tests, clippy and the three verifiers.

### D-127 · Project-root detection through profiles
- **What:** milestone 2's last item. Opening a file asks the profiles first (`LanguageProfile::project_root`, default none). The Rust profile answers with the file's Cargo workspace (`cargo_root`: the nearest manifest, or the one with `[workspace]` above it). Without an answer it falls back to the nearest `.git` folder, then the file's folder. A folder still opens as itself, as IntelliJ does.
- **Why:** a Cargo project inside a bigger repository (OxIDE's fixtures, monorepos) used to open as the whole repository, so its tool windows and search covered everything around it. RustRover opens the Cargo project.
- **Moved** from the app into `oxide_workbench::profile::project_root`, so it's tested (with a made-up marker-file profile; platform crates can't name Cargo).
- **Verified:** a unit test (the profile's project, else the `.git` folder, else the file's folder; a folder is itself); a headless snapshot opening `src/routes/mod.rs` of a fixture copy nested in a folder with `.git` showed `axum-service` as the project (before: the outer folder); all tests, clippy.

### D-128 · Medium-weight tree text, a full-width bottom row, hover docs that stay put (user)
- **Tree text (Chris: "more like RustRover, min 13pt, medium weight"):** `TextStyle` gains `weight` (CSS: 400 regular, 500 medium); the Project tree's labels are 13 px (13 pt on macOS) at 500. Everything else stays 400. Grayscale antialiasing is what we already draw.
- **Bottom tool windows** are now a row under all three columns, not a pane under the editor: the splits nest as `(left | (editors | right)) / bottom`, between the full-height stripes, as in IntelliJ's new UI. Opening the bottom area pushes the left, editor and right columns up together.
- **Hover docs switching (Chris):** moving the mouse from a word into its documentation popup crossed other words. The editor kept the last one as "hovered" (on purpose, so the popup knows it's still about it), and after half a second asked for its docs, replacing the popup while the mouse was inside it. `hover_request` now asks nothing once the mouse has left the editor (`MouseExited`, which an overlay over it causes). Back over a word, it asks again.
- **Verified:** a unit test for the hover rule, which fails without the fix; headless snapshots (zoomed tree text; the Problems row spanning the Project, editor and Cargo columns); all tests, clippy and the three verifiers.

### D-129 · Terminal (user)
- **What:** PLAN §2.9's integrated terminal, the last big Phase 1 feature. A Terminal tool window (bottom, ⌥F12) with tabs from the start (Chris), running `$SHELL` as a login shell in the project root (Chris), on **alacritty_terminal 0.26** (Chris: Apache-2.0, pure Rust; VT parser, grid, scrollback, selection and its own pty, so no separate pty crate). `docs/workbench.md` has the behaviour.
- **New platform crate `oxide-terminal`:** `Session` (model, pty, I/O thread) and `TerminalView` (a kit widget). The workbench's `terminal.rs` owns tabs and lifecycle. The UI never waits on the shell: input is queued to the I/O thread, and output arrives as a wake that repaints only the rows alacritty reports damaged. Idle cost: the I/O thread blocks in `poll`; there are no timers (the cursor doesn't blink).
- **Keys:** OxIDE's keymap turns most keys into actions before widgets see them (ADR 0002). The terminal therefore maps editing actions back to terminal bytes (`action_bytes`), and handles unbound keys (⌃-letters, F-keys, characters) from `KeyDown`. ⌘T is New Session wherever the focus is. In IntelliJ ⌘T is Update Project outside the terminal, which OxIDE doesn't have; revisit when VCS arrives.
- **Fonts:** the editor's JetBrains Mono, then Nerd Fonts (MesloLGS NF, Symbols Nerd Font Mono, Hack Nerd Font Mono). Chris's powerlevel10k prompt showed boxes for its icons until MesloLGS NF (installed) was added to the fallback list.
- **Not yet:** mouse reporting to programs (vim's mouse mode), hyperlinks, search in the terminal, blinking cursor, renaming tabs and showing the running command in them, a settings page (font, shell). Wide CJK glyphs may not span exactly two cells.
- **Verified:**
  - unit tests: key bytes (⌃C, application cursor arrows, F5, ⌥ as Meta); the 256-colour palette; a real login shell whose `echo` output reaches the grid;
  - headless snapshots in a fresh fixture copy with Chris's zsh (oh-my-zsh, powerlevel10k): the prompt with colours and icons, `ls -G` output coloured; ⌘T opened "Local (2)" and `echo second` ran there; `exit` closed it, leaving "Local"; `exit` in the last session hid the tool window;
  - all tests, clippy and the three verifiers.
  
  Not tested: typing in a live window, full-screen programs (vim, htop), heavy output throughput.

### D-130 · Tool window title accessories (user)
- **What (Chris):** the Terminal's tabs belong on the tool window's title row, and this shouldn't be a special case. `ToolWindow::title_accessory` is an optional builder whose widget goes into the header after the title, getting the header's height and the width left. IntelliJ uses this place for tool window tabs and toolbars. All tool windows can use it; the Terminal's tabs and + are the first.
- **`TabBar::inline()`** for shared rows: as tall as the row, as wide as its tabs (so + follows the last tab, as in IntelliJ), shrinking and scrolling when the row is short, no background or bottom border. It's measured from its tabs, so owners update it through `get_mut` to have it re-measured.
- **Verified:** a workbench test (an accessory is in the header, on the title's row, after the title, not in the body); a headless snapshot (Terminal · Local · Local (2) ×, then + on the title row, the session below); all tests, clippy and the three verifiers.

### D-131 · IntelliJ New UI tabs, with a working spinner (user)
- **What (Chris, from screenshots of RustRover):** every tab bar (editor groups, the Terminal) now looks like IntelliJ's New UI. Each tab is a file icon, its title, then a close button. The selected tab is an outlined 28 px pill: grey when its group doesn't have the focus, blue when it does. Inactive tabs have no pill (a faint fill on hover). Colours were sampled from the screenshots: selected #26282c, border #40434a; focused #233558, border #2e4d89. The bar is 38 px (was 34).
- **`TabItem::working`** (Chris) shows IntelliJ's spinner before the close button: 8 dots, the brightest stepping round every 100 ms. Only while shown does it redraw, and only its own rect (timed redraws, so idle stays at 0%).
- **Icons:** editor tabs use the same icons as the Project tree (profiles' first, `Workbench::set_file_icons`, then the generic ones). Terminal tabs have none, as in IntelliJ.
- **Focus:** each frame, every group's bar learns whether the focus is inside its group (`TabBar::set_focused`), repainting only the selected tab when that changes.
- **First user of `working`:** a Terminal tab spins while a command runs in it. On Unix the session keeps a duplicate of the pty's descriptor and compares `tcgetpgrp` with the shell's process id (`Session::busy`; `libc` on Unix only, false elsewhere). It's checked whenever there's output or input, never polled. A command that finishes silently is noticed when the shell's next prompt arrives.
- **Verified:**
  - unit tests: a working tab widens by the spinner, which sits before the close button; focus repaints only the selected tab; a real shell is busy during `sleep 1` and idle after;
  - headless snapshots: editor tabs with Rust/Markdown/TOML icons and the focused blue tab; a split with the unfocused group's tab grey; the Terminal's tab spinning during `sleep 30` and plain after `sleep 1` ended; no `sleep` left running after quitting;
  - all tests, clippy and the three verifiers.

### D-132 · Smooth island corners: blend borders premultiplied
- **Bug (Chris):** island corners had a dark fringe where they curve. An island's corners are a ring drawn over its content: a quad with a transparent fill and a border in the shell's colour (D-108). The quad shader mixed border and fill in straight (unpremultiplied) colour, so at the border's anti-aliased inner edge it blended toward the transparent fill's black. Measured at the editor island's top-left corner: edge pixels of #161719, darker than both the shell (#26282b) and the panel (#1b1c1e).
- **Fix:** the shader premultiplies the border and fill colours before mixing them, then applies coverage. Edge pixels now lie between the two colours (#1f2123, #242528, …). Opaque fills draw exactly as before. Every bordered quad with a translucent fill benefits too, e.g. the terminal's hollow cursor.
- **Verified:** pixel values at the same corner before and after (headless snapshot); all tests, clippy and the three verifiers (partial redraws still match full ones).

### D-133 · Equal window chrome on every side (user)
- **What (Chris):** the chrome around the islands should be the same thickness all round; the bottom was slimmer. Measured: 40 px left, right and top, 26 px at the bottom (the status bar).
- **Fix:** one constant, `RAIL` = a stripe button (28) plus its padding (2 × 6) = 40 px. The status bar is now that tall (its contents stay centred), and the band under the transparent title bar is at least that tall, more only if the system's title bar is taller. Measured after: 40 px on all four sides.
- **Not verified live:** headless snapshots don't have a real title bar. In a window, the top equals the title bar's height if that's over 40 px.

### D-134 · Island corners as IntelliJ's: 10 px (user)
- **What (Chris):** panels' rounded corners should match IntelliJ's. JetBrains' "Supporting Islands Theme" guide gives `Island.arc` = 20 (16 compact) and says arcs are diameters: a 10 px radius. `theme::ISLAND_RADIUS` goes from 8 to 10; every island (editor groups, tool window areas, the spikes') uses it. `Island.borderWidth` (5) isn't taken: our 6 px gaps stay until a theme import (PLAN §2.7) brings the whole set.
- **Verified:** a headless snapshot (corners at 10 px; no tab, tree row or scrollbar clipped by the larger corners); the three verifiers (blits still repaint the island corners they touch); all tests, clippy.

### D-135 · Inter for the UI, an honest editor scrollbar, terminal rows, links, mouse and blinking (user)
- **UI font (Chris: "still looks small and thin", with a RustRover screenshot):** IntelliJ's New UI uses **Inter**, which it bundles; the system font has a much smaller x-height at the same size. OxIDE now bundles Inter 4.1 (Regular, Medium, Bold static TTFs, SIL OFL 1.1, about 1.25 MB, `oxide-render/fonts`). They're registered with the text system at startup, and `theme::UI_FONT` starts with Inter. Side by side with Chris's screenshot at the same scale, the Project tree now matches in size and weight at Inter Regular 13. That replaces D-128's medium weight, which was compensating for the system font. Tool window titles are 13 px in the UI text colour, as IntelliJ's.
- **Editor scrollbar (Chris):** the view may scroll until the last line is mid-view (overscroll), but the thumb was sized and placed against the text's height only, so it reached the track's end early and then ran past it. The thumb now maps over the whole scroll range (text plus overscroll) and ends with the track at the last scroll position (unit test).
- **Terminal rows (Chris: "line height ≠ glyph height"):**
  - cells were 1.25 × the font size, so box drawing didn't join and Powerline separators didn't fill the band. `TextStyle::line_height` 0 now means the font's own line height (parley `MetricsRelative`), which the terminal uses;
  - every row's baseline is placed at the reference line's, since a row with Nerd Font fallback glyphs gets a taller line box;
  - rows are clipped to their cells, so glyphs from a taller fallback font don't spill.

  Still not exact: Meslo's rounded caps are slightly taller than JetBrains Mono's cell and get trimmed flat. Other terminals draw box-drawing and Powerline glyphs procedurally; revisit that if it shows.
- **Terminal links:** ⌘-hover underlines and ⌘-click opens OSC 8 hyperlinks, URLs, and file paths that exist (relative to the shell's start folder, which may differ from where it has `cd`ed), with `:line[:col]` opened in the editor through `WorkbenchHandle::open_at`. There's no pointing-hand cursor yet (the kit has no cursor API).
- **Mouse reporting:** click, drag, motion and wheel reports in SGR or legacy encoding when a program asks; ⇧ bypasses for selection.
- **Blinking caret:** 530 ms on and off while focused, redrawing only its cell, restarting on input and output, like the editor's (D-040).
- **Verified:**
  - unit tests: the thumb's ends; link finding (URLs without trailing punctuation, `path:line:col`, paths that don't exist aren't links); both mouse encodings; with a real shell, an echoed `notes.txt:3:2` and a URL found as links, the file opening through the callback at (3, 2), and `printf '\e[?1000h\e[?1006h'` turning on SGR mouse reporting;
  - headless snapshots: the tree beside Chris's screenshot; the prompt's box corners joining and its band flush;
  - all tests, clippy and the three verifiers.
  
  Not tested live: ⌘-hovering, clicking, blinking in a window, vim's mouse mode.

### D-136 · Static Inter files, not the variable font (revisit)
- **What:** D-135 bundles Inter as three static TTFs (Regular, Medium, Bold, 1.25 MB), not `InterVariable.ttf` (one 880 KB file with every weight, from 100 to 900).
- **Why:** OxIDE's glyph rasterization doesn't apply font variations. `TextSystem` takes a run's synthesis (skew, embolden) but never passes its variation coordinates (`normalized_coords`, e.g. `wght`) to swash's scaler. A variable font would draw every weight at its default instance, so medium and bold text would come out regular. Static files work with what's there.
- **Revisit when:** we want weights other than 400/500/700 (IntelliJ uses SemiBold in places), a smaller download, optical sizing (Inter's `opsz` axis), or variable fonts from users or themes (e.g. a variable JetBrains Mono). It needs: passing parley's per-run normalized coordinates to swash's `ScaleContext::builder(...).normalized_coords(..)`; adding them to the glyph cache key (`GlyphKey`), since the same glyph id rasterizes differently per instance; and re-measuring weight against Core Text (`text-sample` vs `tools/coretext-sample.js`, D-069).
- **(user)** Chris asked for this to be on record for revisiting.

### D-137 · Small tabs for tool window titles (user)
- **What (Chris, with a screenshot of IntelliJ's Terminal title):** tabs have a small variant, used for the Terminal's session tabs. Measured from the screenshot: the pill is 22 px tall (28 normally), with 10 px before the title, and the same font size; only the padding differs. `TabBar::small()`; the Terminal's title accessory is `.inline().small()`.
- **Verified:** a headless snapshot (a 22 px pill with a spinner on the Terminal's title row); all tests, clippy and the verifiers.

### D-138 · Progressive backdrop blur, opt-in (spike) (user)
- **What (Chris):** beyond JetBrains: macOS 26's progressive blur under a panel header (the "scroll edge effect"), opt-in. Chris chose option 2: built properly in the renderer, proven in `kit-spike` first, then brought into the product. Not native: NSVisualEffectView and Liquid Glass blur what's behind the window, not our own drawing.
- **Renderer:** a third kind of drawing, `Backdrop` on a scene layer (`scene.backdrop(..)`):
  - the strip is copied out of the target (`render_region` now takes the target's texture as `source`);
  - a pyramid is built by dual-filter downsampling;
  - the composite samples it at a level rising toward the top edge, with a tent filter, mixes in the tint, and the layer's own content paints sharply over it.

  The main pass is split only at layers with backdrops, and only strips a scissor touches are blurred. Blur textures are cached by size.
- **Mask (Chris):** my first ramps reached full strength too quickly (smoothstep, then full over the top half). Chris asked for a quad-out gradient: the mask fades out from the top edge as 1 − easeOutQuad(1 − t) = t², for blur and tint alike. If "quad-out" meant 1 − (1 − t)² (fast from the bottom), that's a one-line change.
- **Partial redraws stay exact:** a strip's blur depends on everything under it, so the tree widens any damage touching a backdrop to the whole strip, and `scroll_rect` repaints the strip and wherever a blit lays its blurred pixels (like island corners, D-108). A GPU test checks that redrawing only the strip over the previous frame matches a full frame. kit-spike's verifier has new steps scrolling 1, 7 and −3 px under the header; every step matches with 0 differing pixels. A 1 px scroll repaints 4.8 % of the window.
- **Layout gotcha found on the way:** taffy 0.15 follows CSS, so an absolutely positioned child resolves against the nearest positioned ancestor, and the default is `Position::Static`. kit-spike's header first came out 1190 px wide in an 819 px pane, overlapping the scrollbar column; merged damage then repainted 66 % of the window per 1 px scroll. Fix: `Position::Relative` on the parent; a kit test documents the rule.
- **Cost:** a 2400×1520 frame with one 2400×88 strip at 2×: 0.39–0.42 ms vs 0.29–0.36 ms without (CPU + GPU, waiting for the GPU each frame).
- **Seen, not fixed:** with `OXIDE_VERIFY_PNG_DIR` set (slower steps), "3 px back up" once showed 96 differing pixels: a text field's caret (logical x 452, y 112–127, outside the blur) blinking between the partial and the full render. A verifier timing artifact, not the blur; three runs without PNGs were clean.
- **Next (Chris to choose):** where it goes in the product: editor tab bars, tool window titles (content would scroll under them), popups' headers.

### D-139 · A colour gradient over the backdrop blur (user)
- **What (Chris):** a very slight colour gradient over the blur, from the panel colour × 0.25 to transparent. `Backdrop::overlay` (and `Panel::backdrop_overlay`) is a colour mixed in after the blur and tint, at its alpha at the top edge and fading linearly to nothing at the bottom. kit-spike's header uses `theme::BG` at 0.25. I read "× 0.25" as alpha 0.25; the tint (with its t² curve) stays as it was.
- **Verified:** a GPU test (flat grey under a red overlay at 0.25: the top row is a quarter of the way to red, halfway down about half that, the bottom row untouched); a headless verifier frame of kit-spike's header; all tests, clippy and the three verifiers.

### D-140 · Sliding panes keep their content's size; mouse wheels scroll everywhere (user)
- **The blur is parked (Chris):** D-138/D-139's backdrop blur stays in the renderer and kit-spike, unused in the app until there's a use for it.
- **Bottom panels (Chris, with a recording):** while a tool window area slid, its content was re-laid out at every frame's size. The terminal resized its grid and the shell each frame and kept its cursor line in view, so the content jumped. Now the split's sized pane holds its content in a `PaneContent` at the pane's open size while sliding (its live size otherwise, so dragging the divider still resizes). The pane clips, and the moving edge reveals or hides content aligned to the pane's start: a bottom pane's top. Nothing resizes mid-animation. A split test checks a bottom pane's content stays 200 px tall and top-aligned through both slides, and that a divider change still resizes it.
- **Mouse wheels (Chris: the editor only scrolled for big, fast wheel moves):** wheel scrolling feeds momentum, and every frame's step was snapped to whole device pixels on its own. A smooth mouse's fractional line deltas made steps under half a device pixel, and every one rounded away. Now:
  - `SubpixelRest` carries what snapping drops into the next frame, so every wheel event's distance arrives;
  - wheels settle faster and travel a set distance: `Momentum::wheel` with `WHEEL_RATE` 18/s and `WHEEL_GAIN` 1.5 (a 40 px notch → 60 px, three editor lines, over about 0.2 s). Before, it decayed at 4/s and travelled 3.75× the delta (150 px a notch) over about a second.

  Applied to the editor, the kit's scroll view, list view and the Project tree. Trackpads (precise deltas) are unchanged.
- **Verified:** unit tests (ten 4 px wheel events move the editor 60 px; the same for momentum plus snapping on its own; the sliding pane); all tests, clippy and the three verifiers. Not felt with a real mouse: Chris to try.

### D-141 · Code-aware sticky headers (user)
- **What (Chris):** stick the top of a block's declaration to the top of the editor, unsticking once scrolled past the whole block, stacked per level. Only the last header gets a slight light border (like the editor/tabs separator) and a very slight shadow. `docs/workbench.md` has the details.
- **Language-free platform:** the editor knows only a `Scopes` trait (blocks around a line, as line ranges). `oxide-syntax` answers from the tree with the grammar's `scope_kinds`, and the Rust profile lists its node kinds. Attributes are separate nodes in tree-sitter-rust, so an `fn`'s header is its `fn` line, not `#[test]`.
- **Choices:** at most 5 headers (RustRover's default). A header is pushed up by its block's *last* line, so the closing brace shows below the header as it leaves. Headers are drawn on per-header layers (deepest first) so a pushed inner header slides under the outer one. Clicking a header goes to that line, scrolled to where the header was.
- **Not yet:** a setting to turn it off or change the maximum; sticky headers for files without a grammar (LSP folding ranges could supply them); a header for a block whose first line is wider than the view (it clips).
- **Verified:**
  - a profile test (blocks around lines: nesting, a one-line closure left out, an attribute not part of its `fn`);
  - editor-spike's verifier: 7 new scroll steps under sticky headers, 0 differing pixels, headers shown in 5 of them;
  - headless snapshots of a deeply nested file: five headers stacked, then unwinding as the `impl`'s and `mod`'s closing braces arrive;
  - all tests, clippy and the three verifiers.

### D-142 · Run configurations, gutter run markers, the Run tool window
- **What:** the next Phase 1 gap after the terminal: run mains and tests from the editor, as RustRover does. `docs/workbench.md` has the behaviour:
  - green ▶ run markers in the gutter, contributed per extension by profiles (`Contributions::run_markers`);
  - a Run tool window (⌘4) with a tab per configuration;
  - Run (⌃R), Run Context Configuration (⌃⇧R) and Stop (⌘F2) in a new Run menu after Refactor, IntelliJ's macOS keys; ⌘R reruns inside the Run window.
- **Runs are terminal sessions** (`Session::spawn_program`): a pty gives cargo's colours and progress bar for free, and the terminal's `file:line` links make compiler errors clickable. The command line is written into the grid before the process starts. Printing it after spawning lost a race with the program's own output. Stop sends ⌃C (a server's graceful shutdown runs); a signal death reports 128 + the signal.
- **The Rust profile's markers** come from a line scan with brace counting, not the syntax tree: target from the file's place in its package, module path from the file path plus inline `mod`s, and tests from any `#[…test]` attribute. It's enough for rustfmt'd code. **Revisit** with the tree (or rust-analyzer's runnables, `experimental/runnables`) for macros-generated tests and odd formatting.
- **Gutter:** an icon column after the line numbers (22 px instead of 14) holds the ▶, 4 px clear of the number, as IntelliJ's.
- **A latent renderer bug found on the way:** `paint_line` culled glyphs by their pen position. JetBrains Mono draws the second `:` of `::` left of its pen, so when the pen fell just past a partial redraw's clip edge, the colon's ink, inside the redrawn area, was skipped. editor-spike's verifier caught it once the wider gutter shifted text onto a popup's damage edge (18–48 differing pixels, depending on the gutter width). Culling now allows a glyph's size of ink either side of the pen; the verifier is clean at gutter widths 21, 22 and 23.
- **Verified:**
  - unit tests: markers for `main` and for tests by full path (`routes::tests::adds`), plain functions and `main` in a module left out; a program's exit code and the banner before its output; the workbench's markers and context configuration with a made-up profile;
  - headless runs on a fixture copy: Run Context Configuration on a test ran exactly `models::tests::adds_up` (passed, exit code 0); `cargo run` of the server, then Stop, ran its graceful shutdown with no process left;
  - snapshots of the ▶ markers (on `mod tests`, each test, `#[tokio::main] async fn main`);
  - all tests, clippy and the three verifiers.
- **Not yet:** a run configurations editor (arguments, environment), Debug, a test tree with results (IntelliJ's test runner UI), pinned tabs, markers for files without a profile.

### D-143 · Breadcrumbs in the status bar (user)
- **What (Chris):** proper breadcrumbs, like IntelliJ's: not just the file but the symbol. The project, folders and file with icons, then the symbols around the caret (`router()`, `impl<T> Display for Thing<T>`, `fmt()`), with chevrons; clicking a symbol goes to it.
- **Placement:** Chris said "bottom right". I followed IntelliJ's New UI, where the navigation bar is on the **left** of the status bar and the caret position on the right: `line:column` moved to the right segments. Easy to swap if Chris meant the right.
- **Language-free:** symbol kinds and label suffixes come from the profile (`Grammar::with_symbols`); labels are the node's `name` field, else its header up to `{` (and before `where`), whitespace collapsed.
- **Not yet like IntelliJ:** clicking a folder or file crumb does nothing (IntelliJ opens a popup of siblings); no symbol icons; long paths clip on the right rather than collapsing from the left.
- **Verified:** a profile test (`api` › `impl<T> Display for Thing<T>` › `fmt()` for a position inside, nothing outside any item); a workbench test (path crumbs with icons); a headless snapshot (`axum-service › src › routes › todos.rs › router()`, `13:1` on the right); all tests, clippy and the three verifiers.

### D-144 · Languages separate from profiles (user, ADR 0006)
- **What (Chris):** language support is its own thing, separate from a profile's tooling. ADR 0006 has the model and Chris's three choices: the language brings its server and a profile may tune it; `oxide-lang-*` and `oxide-profile-*` crates; the language finds runnables and the profile runs them.
- **Supersedes in part:** D-070 (profiles carried all language-specific features). Profiles still exist and still never appear in platform crates; they now hold only tooling.
- **Done:**
  - `oxide_workbench::language`: the `Language` trait and `LanguageContributions` (grammars, highlighters, file icons, language servers, runnables); `tune_servers` (deep merge), `run_markers` (runnables × runners); `FileIcon`, `GrammarContribution`, `LanguageServer` moved here from `profile`;
  - `profile::Contributions` slimmed to tool windows, actions, tasks, excluded folders, project-file icons, `runners` and `server_settings`;
  - `oxide-lang-rust`: the grammar, queries, scopes and symbols, `rustFile` icon, rust-analyzer (with `checkOnSave` off), runnables (the line scan from D-142, now reporting in-file paths), `workspace_root`;
  - `oxide-lang-markdown`: the block and inline grammars;
  - `oxide-profile-rust`: Cargo sync and tool window, Cargo icons, `target` excluded, the Cargo runner (targets and module paths), Clippy on save as `server_settings`;
  - a second boundary test: language crates run no processes and name no build-tool commands. Checked by adding a `"cargo"` literal to a language crate (it fails).
- **Found on the way (correction to D-143):** editor-spike's verifier failed at the previous commit (1d0e2ed), and in this change too: the `*/` step asserts the comment's end recolours rows below, but `/*` had gone on the last visible line, typing it scrolled the view, and `*/` went three lines below a *different* function. D-143 recorded the three verifiers as passing; this one cannot have passed at that commit, or it depends on something I can't see. `*/` now goes three lines below where `/*` went. With that fixed, a later step showed a real bug it had hidden: an edit with no re-parse yet left a line with `日` holding another line's spans, and parley panicked slicing inside the character. `oxide-render` now fits span ranges to whole characters (and drops ones past the end) before shaping; unit-tested.
- **Verified:** unit tests (settings merge, runnables with and without a runner, Rust runnables, Cargo commands for them, the profile's Clippy settings over the language's, spans inside a character); all tests, clippy and the three verifiers (0 differing pixels); a headless snapshot of the fixture (colours, the Rust and Cargo icons, ▶ on `main`, Cargo synced, rust-analyzer loading).

### D-145 · Breadcrumbs as IntelliJ's navigation bar: popups, symbol icons, collapsing (user)
- **What (Chris):** "the full IntelliJ style implementation" of D-143's breadcrumbs, with language-specific parts in the language (ADR 0006).
- **Popups list what's inside a crumb**, as IntelliJ's navigation bar does (not its siblings): a folder's folders then files, a file's top-level symbols, a symbol's members, the next crumb along selected. Choosing a folder lists it in the same place (drilling down); a file opens; a symbol is gone to. A symbol with nothing inside goes straight to its line, as before. Keys work while it's open (↑/↓, ↵, ⎋).
- **Symbol icons come from the language:** `LanguageContributions::symbol_icons` maps a grammar's node kind (and the kind of the symbol around it) to an icon. The Rust language uses intellij-rust's New UI node icons (MIT): function, method (a function in an `impl` or `trait`), struct, enum, variant, trait, impl, module, macro, union, type alias, const, static, field. Rust's symbol kinds gained type aliases, consts, statics, enum variants and fields, so struct and enum popups list their members.
- **`oxide-syntax`:** symbols are now `Symbol { label, kind, parent_kind, line, start }`; `symbol_children(parent)` walks down to the nearest symbol nodes.
- **Long paths collapse from the left** behind `…` (the last crumb always shows), instead of clipping on the right.
- **Kit:** `PopupItem::icon`, `PopupList::ui_font()` and `max_rows(n)`. **Host:** `OXIDE_SNAPSHOT_INPUT` takes `click:x,y` (logical px), so popups can be checked headlessly.
- **Placement unchanged:** still the left of the status bar, as IntelliJ's New UI (D-143's open question for Chris).
- **Verified:** unit tests (Rust symbols inside a file, an `impl` and a struct, and their icons, method vs function; collapsing widths; a workbench test choosing a file and drilling into a folder through the popup with keys); all tests, clippy and the three verifiers; headless snapshots on the fixture: `src`'s popup (`routes` selected, Rust file icons), `todos.rs`'s (its six functions, `router()` selected), and `impl AppState`'s (six methods with the method icon, `list()` selected).
- **Not yet:** a popup's rows for a folder don't expand in place (IntelliJ's don't either; it drills down); keyboard access to the bar itself (IntelliJ's ⌘↑ "Jump to Navigation Bar"); symbols for files without a grammar.

### D-146 · Tool window tabs stay grey; editor scrollbar drags; line separator, encoding and indent in the status bar; Go to Line (user)
- **Tab close button on hover (Chris's reference, RustRover's terminal):** our hovered `closeSmallHovered` already matched it pixel for pixel (a 16 px circle of `#F0F1F2` at 13%, an 8×8 × in `#80838A`). The difference was the tab beneath: RustRover's selected tool window tab stays grey (`#26282C`, border `#40434A`) while its terminal has the focus; ours turned blue, tinting the circle. Terminal tabs now stay grey; editor tabs still turn blue with focus.
- **Editor scrollbar:** the thumb drags (following the mouse from where it was grabbed, stopping at the ends); a press elsewhere in the track centres the thumb there, as the kit's scroll views. It used to place the caret instead.
- **Status bar (Chris: "file encoding, line indicator, indenting"):** the right side is now segments; the file's position, line separator, encoding and indent are buttons with popups (`docs/workbench.md`).
  - Line separators were not handled at all: a CRLF file kept its `\r`s in the buffer. Now text is `\n` in memory and each file saves with its own separator (`oxide_text::{decode, encode, read_text}`); every read of a file the workbench compares with a buffer decodes the same way, or the watcher would see every CRLF file as changed elsewhere.
  - Encoding: UTF-8 only, with a byte-order mark detected and kept. Other encodings still fail to open (as before).
  - Indent: detected per file (2/4/8 spaces or tabs), used by Tab, Enter and Backspace; `oxide_text::INDENT` is now only the default.
  - **Not yet:** tab characters render as missing glyphs (they always did); the popup offers Tab only to files already indented with tabs. Expanding tabs to tab stops (caret, hit-testing, selection) is its own job.
- **Go to Line:Column (⌘L):** IntelliJ's macOS key, Navigate ▸ Line/Column…, and the position segment. Back returns.
- **Snapshots:** `OXIDE_SNAPSHOT_INPUT` takes `move:x,y` (hover).
- **Verified:** unit tests (format detection and round trips for LF, CRLF, CR and a BOM; indent detection; editing with 2 spaces and tabs; the scrollbar dragging, clamping and track presses; a CRLF file showing CRLF, converting to LF from the popup and saving LF; Go to Line); all tests, clippy and the three verifiers; snapshots of the segments, the indent popup and Go to Line.

### D-147 · Editor minimap (user)
- **What (Chris):** "an optional minimap of the code in the right hand side of the editor window." VS Code's design (IntelliJ has none built in): blocks, not characters (1×2 px per character), in the syntax colours, with a slider over the view; `docs/workbench.md` has the details.
- **Optional:** View ▸ Minimap toggles it for every editor, remembered in the project's state. **On by default** because Chris asked for it; flip `Workbench::minimap`'s default if it should start hidden.
- **Cost, measured headlessly** (`oxide-editor` `minimap_cost`, ignored test; the screen was locked, so no windowed run): scrolling a 100k-line file a row per frame at 2×, 0.14 ms CPU per frame without it, 0.26 ms with it.
- **Verifier:** 11 new editor-spike steps (on; scrolls of 1 px, a row, 500 px and 3 px back; typing; a new line; dragging the slider 1 px and 40 px; a press; off), 0 differing pixels. The first run showed differences on the edit steps because they didn't re-parse (the spike's other edit steps do, as the workbench applies edits to the tree), not from the minimap.
- **Not yet:** the caret line, selections, find results or problems marked in the minimap; rendering characters rather than blocks; a setting for its width or scale.

### D-148 · A thinner status bar, RustRover-sized crumbs and segments (user)
- **What (Chris):** "make the bottom rail smaller, and make the buttons smaller", with a RustRover screenshot. **Supersedes D-133 for the bottom edge:** the status bar is no longer the side rails' 40 px.
- **Measured from the screenshot (1×) and matched:** the status bar 25 px under the islands; hover pills 20 px tall, radius 3, one pixel nearer the top than the bottom; crumb icons 12 px, 6 px before the text; 6 px padding left, 5 right; a 14 px slot per chevron; right-side segments 9 px each side (18 px between texts); the pill colour `#393A3E`.
- **Also as RustRover:** middle folders have no icon; the project crumb has the module icon. Popups still show folder icons.
- **Verified:** a snapshot's pixels (island to window edge 25 px; the pill 20 px); all tests, clippy and the three verifiers.

### D-149 · Status bar 27 px; a hairline left of the minimap (user)
- **What (Chris):** a pixel more above and below the status bar (25 → 27 px), and a hairline on the minimap's left edge, in `theme::SHELL` (the line between the editor and its tabs). The minimap stays on by default, and the breadcrumbs stay on the left (Chris: "perfect where it is"). Scrollbar dragging confirmed with a real mouse.

### D-150 · Tab characters drawn to tab stops; UTF-16 files (user)
- **What (Chris):** fix the gaps from D-146. Chris chose UTF-16 only (detected by its BOM), not legacy encodings.
- **Tabs:** drawn as spaces to the next stop of the file's indent width, through the inlay-hint display line (`inlay::Display::with_tabs`): the tab becomes a space (one byte either way, so no position moves) after an unlabelled insert of the rest of its width. Hit-testing, carets, selections, search matches and underlines all go through that mapping already. The indent popup offers Tab again. **Not yet:** a line being composed with an input method on the caret line shows its tabs as before (that path draws the raw line); the longest-line width for horizontal scrolling counts a tab as one column.
- **UTF-16LE/BE** (`oxide_text::Encoding`): decoded from the BOM, saved with it; the encoding popup converts between UTF-8, UTF-8 BOM and UTF-16. Find in Files and code previews read UTF-16 too.
- **A real bug found:** applying a workspace edit (rename, a fix) to a file not open in an editor read it with `read_to_string(..).unwrap_or_default()`, so a file that wasn't UTF-8 would have been overwritten with the edits alone. Such files are now left alone with an error, and edited files keep their line separator and encoding.
- **Verified:** unit tests (tab stops and positions; UTF-16 round trips both ways with CRLF, a surrogate pair and errors; disk edits keeping CRLF and refusing binary; a UTF-16 file opening, showing UTF-16LE and saving byte for byte); editor-spike: 4 new tab steps (typing one, the caret across it both ways, typing after it), 0 differing pixels; a snapshot of a tab-indented file.

### D-151 · Git: hybrid gitoxide + git CLI, a Commit tool window (user, ADR 0007)
- **What (Chris):** Git integration, decided in ADR 0007: gitoxide for reads and the user's `git` for writes and the network; the first milestone covers changes in the editor, a Commit tool window (non-modal), a side-by-side diff viewer, and the Log, blame, branches and push/pull.
- **`oxide-git`:** `Repo` (discover, status, a file's text at `HEAD` or a commit, branches, the log, blame, one commit), `diff` (line hunks and word changes, imara-diff histogram), `cli` (commit the files chosen, rollback, push with upstream on first push, pull, fetch, switch or create branches, a commit's files).
- **Dependencies:** gix 0.90 without default features (`status`, `blame`, `revision`, `blob-diff`, `dirwalk`, `index`, `excludes`, `attributes`, `sha1`); 165 crates, no `-sys` crates (zlib is `zlib-rs`). imara-diff 0.2. All MIT or Apache-2.0.
- **Verified:** unit tests against real temporary repositories (status kinds, `HEAD` text with CRLF normalised, log, blame, branches; committing two of three changed files, rollback restoring CRLF content, creating and switching branches).

### D-152 · Git in the editor: change markers, status colours, rollback, fetch/pull/push
- **What:** the first part of ADR 0007's milestone. `docs/workbench.md` (Git) has the behaviour.
- **Threading:** one `git-reader` thread for status, `HEAD` texts and diffs. It coalesces what's queued: status once, then only the latest diff per editor. Diffs are sent a rope clone, not a copied string. The `HEAD` text cache clears when `HEAD`'s id changes. Each write (`git` process) runs on a thread of its own. Results apply only to the text version they were computed for.
- **Noticing outside changes:** the file watcher now makes a batch when `.git/HEAD`, the index or refs change, though `.git` stays excluded otherwise; any batch refreshes status.
- **Colours:** Darcula's `FileStatus` colours (I couldn't confirm the New UI's exact values, so these are IntelliJ's older ones); change bars green `#549159`, blue `#375FAD`, grey `#868A91` (approximations of the New UI gutter).
- **gix needed its `parallel` feature** for the repository to be shareable across threads; still pure Rust (171 crates).
- **Verified:** unit tests (hunks carry the text they replaced; Git state paths; the gix and CLI tests of D-151); editor-spike: 3 new steps (markers appearing, moved by a new line above them, cleared), 0 differing pixels; snapshots of a fixture copy made into a repository with a modified file and an untracked one: blue and green bars and a deletion mark, the untracked file red in the tree, the tab blue.
- **Not yet:** folders coloured by their contents (IntelliJ doesn't by default either); a progress bar for push and pull (they show in the status bar when done); conflicts' own UI.

### D-153 · Diff viewer, side by side
- **What:** ADR 0007's diff viewer. The right side is a shared view of the document (`EditorView::share`), so it's editable and stays in step. The left is `HEAD`'s text, read-only, coloured with the syntax layer's code styler (files under 5,000 lines, the size parsed synchronously on opening). New editor API: `set_backgrounds` (line tints, and boundary lines for changes on the other side) and `set_scroll_y`.
- **Divider:** IntelliJ's curved bands joining each change, drawn as one-pixel columns eased with smoothstep, since quads are the renderer's only shape. It repaints (a 30 px column) when either side scrolls or moves.
- **Kept level:** scrolling one side sets the other through the hunks; that programmatic scroll repaints the other pane whole rather than blitting it, because there's no event to blit from. Revisit if diffs of long files scroll slowly.
- **A diff is a tab** whose document path is the file's with the name `Diff: name`. Nothing on disk has that path, so saving, watching and restoring tabs pass over it.
- **Verified:** unit tests (lines mapped across insertions and deletions both ways; word highlights on a modified line); a snapshot of a diff with a deletion, a modification and an addition, the bands joining them.
- **Not yet:** diffs between two commits (the Log will need them); next/previous change keys; a unified view.

### D-154 · The Commit tool window (user, ADR 0007)
- **What:** ADR 0007's non-modal Commit tool window (Chris's choice over the modal dialog). `docs/workbench.md` (Git) has the behaviour.
- **Keys:** ⌘0 toggles it and ⌘K opens it with the message focused (IntelliJ's macOS keys); Git ▸ Commit….
- **The message box is an `EditorView` in a new plain mode** (`EditorView::plain`: no gutter, line numbers or minimap, and a placeholder). Multi-line editing, undo and the keymap come with it.
- **A real-world case found while testing:** `git add -A -- <path>` refuses a path under an ignored folder even if the file is tracked, so the first live commit failed. Tracked files are now staged with `git add -u` and new ones with `git add`. Unit-tested.
- **Icons:** IntelliJ's New UI `toolwindows/commit` and `vcs` (20×20), and `vcs/revert`, `diff`, `fetch`, `push`, `update` and `general/refresh` (Apache-2.0, credited in `oxide-ui/icons/README.md`). I couldn't find the branch icon's path in intellij-community, so the branches widget will be text only for now.
- **Verified:** a unit test of the list (changes ticked, unversioned not, ticks kept across status updates, group boxes); the CLI test above; headless runs on a fixture copy: the window with both groups, and a commit made by typing a message and clicking Commit (`[main f353d6b] Add a health route`; the message cleared, the change markers and tab colour gone).
- **Not yet:** changelists, partial commits (chunks), commit checks (IntelliJ's reformat or analyse before commit), a confirmation before Rollback (IntelliJ asks), keyboard toggling of checkboxes (Space).

### D-155 · The Git log with its graph
- **What:** ADR 0007's Log: the Git tool window (⌘9). `docs/workbench.md` (Git) has the behaviour.
- **Graph layout** (`oxide_git::graph`, unit-tested): lanes keep their place so lines passing through stay straight; a first parent waiting in a lane further right bends into the commit's lane, keeping the main line on the left, as IntelliJ does.
- **Lines are drawn as runs of 2 px quads** (no line primitive; a new primitive would need a decision, `rendering.md` §9). It's cheap for the few lanes in view; revisit if wide histories show it.
- **Kit:** `EventCx::reveal_rect` / `WidgetTree::reveal_rect` scroll a part of a widget (the selected row) into view through the scroll views above it.
- **Fixed while testing:** a merge's files came back empty (`git show --name-status` lists none for a merge); they're now listed against the first parent (`git diff-tree -m --first-parent --root`). Unit-tested along with a first commit's.
- **Verified:** unit tests (one line of history; a branch and merge; dates as shown; refs; merge and first-commit files); headless runs on a fixture copy with a branch, a merge and a tag: the graph, labels, details, and a commit's diff of an added file.
- **Not yet:** filters (branch, author, path, text), the branches tree on the left of the log, cherry-pick and other actions on commits, IntelliJ's colour per branch (colours here are per lane).

### D-156 · Blame (Annotate), the branches widget, Git operations in the background tasks
- **What:** the rest of ADR 0007's first milestone. `docs/workbench.md` (Git) has the behaviour.
- **Annotate** maps `HEAD`'s blame through the file's current hunks (unit-tested), so lines changed since `HEAD` show none, and it updates as you type. New editor API: `set_annotations` (the gutter widens by the longest label) and `take_annotation_clicks`.
- **The branches widget is in the status bar** (`Git: main`, IntelliJ's classic UI), not the New UI's title bar: our title bar has no widgets yet. **Revisit** when it does; it's a small move. The new branch prompt reuses Go to Line's popup (`show_titled`, `take_text`).
- **Push, pull and fetch progress:** shown as running in the background tasks indicator (no percentage; git's progress output isn't parsed yet), with git's last line or error in the status bar when done.
- **Verified:** unit tests (current lines mapped to `HEAD` lines through a change, an addition and a deletion; dates); editor-spike: 4 annotation steps (shown, a 1 px scroll, typing, hidden), 0 differing pixels; all tests, clippy and the three verifiers; headless runs on a fixture copy: annotations on every line, the branches popup, and switching to `feature` from it (the repository switched, and the status bar followed through the watcher).
- **ADR 0007's first milestone is complete.** Not yet: merge conflict resolution (IntelliJ's three-way merge), stash/shelve, cherry-pick and rebase from the log, partial commits, git's progress percentages, blame's colour scale by age, a commit popup on hovering an annotation.

### D-157 · Git read costs, measured
- **On this repository** (release build, `oxide-git`'s ignored `timing` test): status 6.5 ms cold, 3.5 ms warm; the log (127 commits, every branch) 2.6 ms; its graph 0.02 ms; blame of the workbench's `lib.rs` (4,072 lines, 617 ranges) 34 ms; that file's `HEAD` text 0.9 ms; its diff against the working copy 0.25 ms (no changes; imara-diff's histogram on 4,000 lines).
- **All run on the reader thread**, so none of this is on the UI thread; status runs after every watcher batch, which this cost allows. **Revisit** on a large repository (rust-lang/rust): status and blame there will be much slower, and status may need debouncing or restricting to changed paths.

### D-158 · Git features without a repository, and noticing one created later (user)
- **What (Chris):** he opened a folder with no repository, ran `git init`, and none of the Git features appeared: the repository was only looked for when the window opened, and the Commit and Git windows were only added if it existed then. Chris: make them appear even without a repository.
- **Now, as IntelliJ:** the windows and the Git menu are always there. Without a repository the windows show "This project isn't in a Git repository" and Create Git Repository… (also Git ▸ Create Git Repository…). Every status refresh, which runs after each watcher batch, looks again. So `git init` from the button or a terminal switches everything on with no restart.
- **Verified:** headless runs on a fresh folder: the Commit window's placeholder; clicking Create Git Repository… made `.git` and switched the window to its changes (the file unversioned, `Git: main` in the status bar); and with the app running, `git init` from a shell did the same through the watcher.

### D-159 · Settings: a dialog over `settings.toml`, global with project overrides (user, ADR 0008)
- **What (Chris):** ADR 0008. Settings are declared (`SettingDef`), stored in a readable TOML file that applies live when edited by hand, and may be overridden per project. The window is IntelliJ's dialog. The first pages cover appearance and editor, the keymap, version control, and pages from languages and profiles.
- **Built in stages, each committed:** the model and file with the settings applied; the dialog; the Keymap page; font settings. Later entries record each stage.

### D-160 · Settings, stage 1: the model, the file, and applying them
- **What:** ADR 0008's model (`settings.rs`) and every setting the first pages will show, applied live. `docs/workbench.md` (Settings) lists the keys.
- **Choices:**
  - only values that differ from the defaults are written;
  - keys nothing declares are kept, so a newer OxIDE's settings survive an older one saving;
  - an invalid value is clamped (numbers) or ignored;
  - a project override exists only where it makes sense (indent, check on save, sign-off, fetch on start).
- **The minimap's remembered state** (D-147, per project) is now the global setting `editor.minimap`. A project that had it hidden carries that over once.
- **The editor's line height stopped being a constant** (`EditorView::set_font`; `LINE_HEIGHT` is just the default). The rename field and the diff divider read the editor's own font and line height.
- **Language and profile settings:** `ServerConfig` lets a language or profile shape its server from settings. Clippy on save moved from a fixed profile setting to the Cargo profile's `cargo.check_on_save` / `cargo.check_command` (per project). Profiles' tasks get `settings_changed` (Cargo's sync on manifest changes). Indent detection now reports when it can't tell (`oxide_text::detected_indent`), so the configured indent applies then.
- **Verified:**
  - unit tests: defaults, global and project values, clamping and checks; the file's nested tables, live reload after a hand edit, unknown keys kept, bad TOML reported; settings declared after loading adopting the file's values; keymap overrides round-tripping; settings reaching an editor (minimap, font, the project's indent); sign-off;
  - editor-spike: 4 new steps (a bigger font and taller lines with a 1 px scroll, and back), 0 differing pixels;
  - all tests, clippy and the three verifiers.

### D-161 · Settings, stage 2: the dialog
- **What:** ADR 0008's dialog; `docs/workbench.md` (Settings) has the behaviour.
- **Declarative pages, imperative frame:** the rows are `kit::view` components (as ADR 0003 asks for forms and settings); the tree, the scroll view and the buttons are ordinary widgets. Rows keep their state by position, so a page is built fresh when another is chosen and the old one torn down: new kit API `view::host` → `Hosted::remove`, which drops its components' state (`hosting` never could).
- **Choices are a row of buttons** with the current one highlighted, not IntelliJ's combo box: the kit has no dropdown yet. It works for the two or three options there are; **revisit** with a pop-up button when a setting has more.
- **Verified:** a unit test (the page tree's order, indentation and search filtering); headless runs on a fixture copy with its own state folder: the dialog, the Editor group page, unticking the minimap and pressing OK (`settings.toml` written with only `minimap = false`, the minimap gone), and editing `settings.toml` by hand while the app ran (the minimap back, the font 16 px with 24 px lines, through the watcher).

### D-162 · Settings, stage 3: the Keymap page and keymap overrides
- **What:** ADR 0008's Keymap page; `docs/workbench.md` (Settings) has the behaviour.
- **Model:** an override is an action's whole list of keystrokes (`[keymap]` in `settings.toml`; an empty list unbinds it). The defaults are the window's keymap as installed, kept by the workbench. New kit API: `WindowDelegate::keymap` (each frame; returning true rebuilds the native menu), and `Keymap::unbind_action` / `bind_keystroke` / `actions_for`.
- **Recording a shortcut reads a raw key event,** the one exception to ADR 0002's rule (raw keys only for text): it's choosing a command's key, not running one. A shortcut needs ⌘, ⌃ or ⌥, or a function key, so a plain key is never bound (D-057).
- **A kit fix found by the page:** focusing a widget taller than its scroll view (the long list) scrolled to its end, so the click after landed on the wrong row. A big child that already shows now stays put; one out of sight brings its start in.
- **Verified:** unit tests (a shortcut moving from another action and applied to a keymap; overrides reaching the window's keymap and going back when removed); a headless run removing Commit…'s shortcut through the page and OK (`[keymap.git] commit = []` written); all tests, clippy and the three verifiers.
- **Not yet:** IntelliJ's keymap presets and their inheritance, two-keystroke shortcuts, mouse shortcuts, a conflict prompt (the shortcut just moves, and the page says so).

### D-163 · A hairline between the gutter and the code (user)
- **What (Chris):** a hairline border between the line numbers and the code. It's the gutter's last pixel column, in `theme::SHELL` (the colour of the minimap's hairline and the editor/tabs separator). It sits in the gutter, so it never moves with horizontal scrolling or rides a blit, and sticky header rows draw it too. Plain editors (the commit message) have no gutter and no line.
- **Verified:** a snapshot's pixels (one column of `#26282B` at the gutter's edge); all tests, clippy and the three verifiers.

### D-164 · Tooltips (user)
- **What (Chris):** tooltips on the rail icons. Built in the kit rather than in the stripe buttons: `Widget::tooltip(pos)`. The tree waits until the mouse has rested 600 ms (a timer, so idle stays idle), shows a `Tooltip` overlay below the pointer, and closes it when the mouse moves somewhere the answer differs, a button or key is pressed, or the pointer leaves the window.
- **Using it:** tool window buttons show their name and shortcut (`Commit ⌘0`, from the tool window's keys), and the Commit window's toolbar its buttons' names.
- **Verified:** a kit test (not straight away; after resting; kept while moving within; closed by a key; not back until the mouse moves); a snapshot of `Commit ⌘0` over the rail; all tests, clippy and the three verifiers.

### D-165 · The debugger: DAP, the adapter from the language, the build from the profile (user, ADR 0009)
- **What (Chris):** ADR 0009. The debug adapter is a component of the language (Rust: `lldb-dap`), the build a profile's (Cargo). The first milestone covers breakpoints and stepping, the Debug tool window, inline values and Evaluate, and conditional breakpoints, in IntelliJ's Debug window. Built in stages, each committed and logged.

### D-166 · Debugger, stage 1: the DAP client (`oxide-dap`)
- **What:** ADR 0009's protocol layer. `DapClient` starts the adapter as a child process, with a writer thread and a reader thread. Responses, events and the adapter's own requests arrive as `DapEvent`s with a waker, so the UI thread never waits. The framing is `oxide-lsp`'s (`Content-Length`), reused. `protocol` has the requests and replies used: initialize, setBreakpoints (conditions, hit counts, log messages), threads, stackTrace, scopes, variables, evaluate, stepping, and the stopped and output events.
- **Finding the adapter (`find_adapter`):** a full path as given; otherwise on macOS Xcode's (`xcrun -f`) before the `PATH`. The swiftly `lldb-dap` found first on this Mac's `PATH` answers `initialize` but exits silently on `launch`; Xcode's works. I think its debug server isn't signed to debug other processes, but that's unconfirmed.
- **Two lessons from the end-to-end test, for the IDE:** breakpoints must use the path the compiler was given (canonical here and in Cargo builds; a `/private/var` vs `/var` difference silently left one unresolved), and `launch`'s reply may come before or after `initialized`.
- **Verified:** an end-to-end test against Xcode's `lldb-dap` with a Rust program compiled with debug info: a breakpoint stops it, the stack (`add` called from `main`, the right line and file), a local's value (`sum` = 42), evaluating `a + b`, stepping out, running to the exit. It skips, saying so, without an adapter or `rustc`. `oxide-git` and `oxide-dap` joined the platform boundary test.

### D-167 · Debugger, stage 2: breakpoints, sessions and the Debug window
- **What:** ADR 0009's second stage; `docs/workbench.md` (Debugger) has the behaviour. New contribution types: `language::DebugAdapter` (Rust: `lldb-dap`, setting `rust.debugger.path`) and `profile::DebugRunner` / `DebugPlan` (Cargo: build, then the executable from cargo's JSON messages). `RunMarker` now carries its runnable and language, so a ▶ can be debugged as well as run. The workbench's `debug.rs` holds the breakpoints, the session's state machine over `oxide-dap` and the Debug tool window. New editor API: `set_breakpoints` / `breakpoints` / `take_gutter_clicks`, `set_execution_line`, `set_debug_values` (drawn, wired in stage 3). Each repaints only the rows whose mark, line or value changed.
- **Choices:**
  - the build runs on its own thread, not as a Run window session: its standard output is cargo's JSON (needed for the executable), so only standard error is worth showing, in the Debug Console;
  - the first stack frame **with source** is selected, so a stop inside the standard library shows the caller in the user's code, as IntelliJ does;
  - breakpoints live in memory for now: **revisit** to remember them in the workspace state (D-105) with stage 4's Breakpoints dialog;
  - a `TabBar` without `on_close` now has no close buttons (views, not documents: Debugger and Console).
- **Rust formatters:** newer toolchains no longer ship `lldb_commands`; `lldb_lookup.py` registers the formatters when imported, so the file is sourced only when present. Values read as Rust (`size=2`, `{id:…, title:"Water plants", …}`). lldb still prints that it has no Rust language plugin; the formatters work regardless.
- **Verified:**
  - unit tests (breakpoints toggled, followed through edits, sent 1-based, disabled ones not sent, kinds; frame labels);
  - editor-spike: 9 new steps (a breakpoint, a conditional one, the execution line arriving and stepping one row, values appearing and one changing, resuming, a line typed above the breakpoints moving them, removing them), 0 differing pixels; all tests, clippy and the three verifiers;
  - headless runs on a fixture copy with a test added: ⌘F8 then ⌃⇧D built it, stopped at the breakpoint (execution line, the frames, `tags`, `todo`, `count` after F8 with Rust values, `todo` expanded to its fields); Resume ran the test to `ok` and exit code 0 in the Console, and the execution line went away. The first run reported "The build failed": the copy didn't compile after earlier typing tests, and the Console showed cargo's errors, as it should.
- **Not yet:** inline values, Evaluate Expression and watches (stage 3); the breakpoint popup for conditions, hit counts and log messages, the Breakpoints dialog, a ▶ popup offering Debug, Run to Cursor (stage 4); attaching to a process; several threads (the stopped one is used); a divider between Frames and Variables.

### D-168 · Breakpoints left of the line numbers (user)
- **What (Chris):** a breakpoint shows to the left of its line number, not instead of it (D-167 covered the number, as IntelliJ's New UI does). The gutter gained an 18 px breakpoint column before the numbers (8 px wider than before, in every editor with a gutter); a click anywhere in the column or on a number toggles one.
- **Verified:** a snapshot with one breakpoint clicked and one set with ⌘F8, both dots left of their numbers; all tests, clippy and the three verifiers.

### D-169 · Tooltips: the next one at once (user)
- **What (Chris):** with a tooltip showing, hovering another trigger within 0.25 s shows its tooltip immediately. Leaving a shown tooltip's trigger (to anywhere: a gap, or a widget without one) starts a 250 ms grace; a trigger reached in it shows its tooltip without the 600 ms wait, and that one starts a new grace when left, so running along the rail shows each in turn. A click or key ends the grace, as they close the tooltip. It also covers one widget with several answers (the Debug toolbar's buttons).
- **Verified:** a kit test (two buttons with a gap: across the gap at once; after the grace, the full wait again; none after a click); a snapshot with the Find tooltip up 150 ms after moving to it from Problems' tooltip; all tests, clippy and the three verifiers.

### D-170 · Run configurations (user, ADR 0010)
- **What (Chris):** ADR 0010, to test the debugger effectively: named, kept configurations. The run widget is in the title bar (IntelliJ's New UI); the first version has temporary configurations from a ▶, the Edit Configurations dialog, configuration types from profiles plus a platform type, and the Run…/Debug… popups; each configuration is stored in the project file or in the workspace state, as IntelliJ's "Store as project file". Built in two stages, each committed.

### D-171 · Run configurations, stage 1: types, storage, the title bar and the popups
- **What:** ADR 0010 except the dialog; `docs/workbench.md` (Run configurations) has the behaviour.
- **Configuration types replace D-142's runners and D-167's debug runners.** A ▶ now makes a configuration (type, name, values) through its type, and running or debugging always goes through a configuration, so a ▶, the title bar and the popups share one path. `RunMarker` carries the configuration it makes; `RunConfig` gained `env` (and `Session::spawn_program` an environment).
- **Choices:**
  - values are strings by field key, so the project file stays readable and types need no serialisation code;
  - the Cargo type is one command line (RustRover's), not separate fields for command, package and target: it's what the ▶ produced already, and anything Cargo accepts can be typed;
  - debugging derives the build from that command line: `run` → `build`, `test` → `test --no-run`, adding `--nocapture` to a test's arguments; other subcommands can't be debugged, and it says so;
  - a ▶ reuses a configuration with the same type and values rather than making another (IntelliJ does the same);
  - the run widget is drawn by one widget absolutely positioned at the title bar's right, so the project name stays centred. The title row became `position: relative` for that. **Not yet:** without a transparent title bar (Windows, Linux), the title row has no height and the widget doesn't show. **Revisit** with the Windows port: it needs a toolbar row there.
- **Verified:**
  - unit tests (argument splitting and quoting, environment parsing; temporary configurations reused, capped at five, saved; commands carrying the name and environment; shared ones in the project file with `$PROJECT_DIR$`, the rest in the state, and a round trip; the Cargo type's configuration for a test, and its debug plans for `test`, `run -- args` and `fmt`; a ▶ through Run Context Configuration; an environment variable reaching a program);
  - all tests, clippy and the three verifiers;
  - headless runs on a fixture copy: the ▶ menu (Run and Debug 'Test todo_keeps_its_tags'); ⌃⇧D making the temporary configuration, the title bar showing it with Cargo's icon and a red Stop, the debugger stopping at the breakpoint; the dropdown with the configuration marked temporary and Save; the configuration and selection back after a restart from the workspace state; the Run… popup.

### D-172 · Run configurations, stage 2: Edit Configurations
- **What:** ADR 0010's dialog; `docs/workbench.md` (Run configurations) has the behaviour. It reuses the Settings dialog's frame (its scrim, now shared) with an imperative list and a declarative form per configuration, rebuilt when another is selected, as the Settings pages are. New kit API: `LabelView::width`, so a form's labels line up.
- **Choices:**
  - a temporary configuration edited in the dialog stays temporary until Save, as in IntelliJ; Copy makes a kept one;
  - names are tidied only when applied (an empty one becomes "Unnamed", a repeat gets "(2)"), so typing a name never fights the field;
  - the shared file's keys come out sorted (`toml`'s table), so `name` and `type` aren't first. **Revisit** with `toml`'s `preserve_order` if it reads badly; it would also order `settings.toml`.
- **Verified:** unit tests (the list grouped by type, unknown types kept at the end, names tidied; Copy and Remove in the draft, the form's defaults written into it, Cancel closing it); all tests, clippy and the three verifiers; headless runs on a fixture copy: the dialog with the temporary configuration; Save, Store as project file and `RUST_LOG=debug` then OK wrote `.oxide/run.toml` (`cwd = "$PROJECT_DIR$"`, the environment) and left only the selection in the workspace state; after a restart, ⌃R ran it from the file and the test passed.

### D-173 · Run/Debug Configurations, redone after IntelliJ's (user)
- **What (Chris):** the first dialog (D-172) was "miles away" from IntelliJ's; Chris's reference is IntelliJ's Run/Debug Configurations with a Cargo configuration. It's rebuilt to that: a title; an icon toolbar (Add, Remove, Copy, Move Up, Move Down; IntelliJ's icons) over a tree grouped by type; a two-column form (name with Store as project file on one row, a divider, the type as a bold heading, its fields with placeholders and help under them, environment variables, the debug adapter, a wrapped command line preview); hairlines between parts; Run and Debug with icons at the bottom left, Apply enabled only once something changed.
- **Model changes:**
  - Cargo now has IntelliJ's separate **Command** (`cargo`) and **Arguments**. Configurations saved by D-171's version (arguments in `command`) are upgraded when they load (`ConfigType::upgrade`), and the type still reads that shape;
  - working directories are kept relative to the project (empty for its root, shown as "Project root"), also on load;
  - a debuggable configuration chooses its debug adapter (`adapter`; empty: the language's first), so a language with several (lldb-dap and CodeLLDB, say) can offer them. Only lldb-dap exists today.
- **New kit API:** `PopUpButton` and `view::picker` (the combo box the Settings dialog lacked, D-161; its choices still use buttons, a **revisit**); `IconBar`; `Button::icon` and `set_enabled`; `label(..).bold()` / `.mono()`; `EventCx::show_overlay` / `add_child` / `widget_frame`; `WidgetTree::contains`.
- **Left out of the reference:** "Run on" (no remote targets), Modify options, the "open the tool window when started" option, the folder and macro buttons beside Working directory (no native folder picker yet) and the environment table editor, "Edit configuration templates…". The Commit and Debug windows still have their own copies of the icon toolbar; they can move to `IconBar`.
- **Verified:** unit tests (the tree's groups, closed groups and unknown types; names tidied; Copy, Move Down, Remove, Apply enabled only while the draft differs, Run from the footer; the command line wrapping; Cargo's old shape still running); all tests, clippy and the three verifiers; headless snapshots on a fixture copy: the dialog with an upgraded configuration (cargo / its arguments / Project root / RUST_LOG=debug / Default (lldb-dap) / the command line on two lines), the debug adapter list open, and Add's list of types.

### D-174 · Run configuration templates move to languages (user, ADR 0011)
- **What (Chris):** "all the run configuration templates live with the language; the profile contains mostly OxIDE extensions like tool windows, automatic pulling of deps." ADR 0011, partly superseding ADR 0006's "language crates run no tools" and moving ADR 0010's types out of profiles. The ▶ keeps coming from the language's runnables through a configuration type (Chris's second answer), now the language's.
- **Done:** the Cargo type (`run.rs`, with its tests) moved from `oxide-profile-rust` to `oxide-lang-rust`, with the Cargo icon (intellij-rust, MIT; credited). `LanguageContributions::config_types` replaces `profile::Contributions::config_types`. The boundary test allows tools in a language crate's `src/run.rs` only. CLAUDE.md's language and profile rules, `workbench.md` and the code comments that described profiles' runners are updated.
- **Verified:** all tests (the moved Cargo tests now run in `oxide-lang-rust`; the boundary test passes with the new rule), clippy and the three verifiers; a headless run on a fixture copy: ⌃⇧R made and ran the test's configuration through the language's type, and the dialog shows it as before.

### D-175 · Detected run configurations from the Cargo workspace
- **What (Chris):** "populate the run configuration with sensible defaults based on the cargo config", as his reference dialog does. A configuration type may detect configurations (`ConfigType::detect`); Cargo's, in the language's run templates (ADR 0011), lists `cargo run <bin>` for every binary of every workspace member and `cargo test <package>` for every member (sorted by name), from `cargo metadata --no-deps`.
- **Choices:**
  - detected configurations aren't stored; editing one makes it the user's (`adopt_edited`) and a saved one of the same name overrides the detected one, as the reference's note says. They can't be removed, since they'd come back on the next detection;
  - detection runs on a worker thread (it starts a process; 21 ms on this 22-package workspace, ~20 ms on the fixture), when the project opens and when the dialog opens. **Not yet:** on a manifest change (the profile's sync sees those; the language's templates don't). **Revisit** if new targets not showing until the dialog opens gets in the way;
  - examples, benches and per-target test configurations aren't suggested, to keep the list short (the reference doesn't either); the ▶ makes those;
  - with nothing selected, the first detected configuration becomes the title bar's.
- **Verified:** unit tests (a workspace's binaries then its tests from `cargo metadata` JSON, non-members left out; detected ones first, yielding to a saved one, not stored, replaced on re-detection, and the user's once edited); all tests, clippy and the three verifiers; headless runs: the fixture's `cargo run axum-service` and `cargo test axum-service` with the note, Remove disabled and Apply off; OxIDE's own workspace (opened read-only with a state folder of its own) listing `cargo run oxide`, the spikes and a `cargo test` per crate, `cargo run oxide` selected in the title bar.

### D-176 · The Run window as IntelliJ's console: pipes, red standard error, a toolbar (user)
- **What (Chris):** make the Run panel look like his reference (IntelliJ's): a ▶ on each run's tab, the console toolbar, the command line in italic grey, standard error in red. Asked how to capture output, Chris chose **pipes** over keeping D-142's pseudo-terminal: standard error can only be told apart on pipes. This supersedes D-142's choice of a terminal session for runs (shells in the Terminal window keep theirs).
- **How:** `oxide-terminal`'s `Session::spawn_piped` runs the program with piped standard input, output and error, in its own process group; two threads copy output and error into the same terminal grid (error wrapped in red; a bare `\n` gets its carriage return), and a third reports the exit once both are drained. Typing is a line editor (green echo, Backspace, Return sends the line, ⌃C sends SIGINT to the group, ⌃D closes the input); Stop and dropping the tab end the whole group. `Session::find` searches the output (alacritty_terminal's regex search, the text escaped, any case) and selects the match.
- **Consequences:** programs see no terminal, so colours and progress bars mostly switch off and full-screen programs can't run in the Run window (as in IntelliJ without "Emulate terminal in output console"); per-configuration emulation is a **revisit** if it's missed. Windows: interrupting a piped program isn't done yet (no signals); Stop ends it when the tab goes.
- **Left out of the reference's toolbar:** Soft wrap (the output grid always wraps; turning that off needs horizontal scrolling) and Settings (nothing to set yet).
- **Verified:** unit tests (standard error red and output not, a typed line with a Backspace reaching the program's input, the exit code; find: the newest match first, any case, special characters taken literally, then the older and the newer); all tests, clippy and the three verifiers; headless runs on a fixture copy: the tab's ▶, the toolbar (Stop disabled once finished), the italic grey command line, cargo's "Finished"/"Running" in red, the test's output plain, and Find selecting "cargo test" with its field in the toolbar's row.

### D-177 · The Run window's toolbar in groups, hairlines and the console's spacing (user)
- **What (Chris), against his reference:** a hairline between the title and the toolbar and between the toolbar and the output; the toolbar's buttons in IntelliJ's groups (Rerun, Debug, Stop | Find, Scroll to the End, Clear All | the gear), the gear (missing before) opening Edit Configurations at the run's configuration; the output's padding.
- **How:** `IconBar::groups` (a short separator line between groups, 13 px); hairlines in the shell's colour; the output inset 6 px; and the console's rows 20 px apart, the editor's spacing as in the reference, through `TerminalView::row_height` (the extra split above and below, on device pixels). The Terminal window keeps the font's own height so box drawing joins up (D-135).
- **Verified:** all tests, clippy and the three verifiers; headless runs on a fixture copy: the hairlines, the three groups with their separators, the 20 px lines with the italic command line and red standard error, Find in the toolbar's row, and the gear opening the dialog at the run's configuration.

### D-178 · The title bar's run widget while running, as RustRover's; runs end with the IDE (user)
- **What (Chris):** match RustRover's widget while running: Rerun on a filled green button, Debug as it was, Stop on a filled red button. Rerun shows while the **selected** configuration runs (or is debugged); Stop while anything does. The icons are IntelliJ's `run/rerun` and `run/stop` in white (`runRerunOnFill.svg`, `runStopOnFill.svg`, marked modified in the icons' README).
- **A bug found doing it:** a program run on pipes (D-176) outlived the IDE: nothing hangs up on it as on a pty, and sessions aren't dropped when the app exits. Quitting (and a snapshot's end) now ends every run's process group (`Session::terminate`, SIGTERM) and the debug session, in the workbench's `will_exit`. Found because the fixture's server was still listening after a snapshot; checked fixed the same way.
- **Verified:** all tests, clippy and the three verifiers; a headless run on a fixture copy: `cargo run axum-service` chosen from the dropdown and run, the widget showing the green Rerun and red Stop (and the Run window the server's log), and the server gone once the app exited.

### D-179 · Debugger, stage 3: inline values, Evaluate, watches, hover values, threads
- **What:** ADR 0009's third stage, plus what stage 2 left out; `docs/workbench.md` (Debugger) has the behaviour. One variables tree serves the frame, Evaluate's result and a hover's value (`VarTree`); the frame's is refreshed as a unit (watches, then scopes and locals), and late answers for an older refresh are dropped.
- **Choices:**
  - inline values go on the first line of the stopped function that mentions each local (IntelliJ shows them where they're declared): the function is found by its frame's name above the execution line, so another function's variable of the same name isn't used; values are cut at 60 characters;
  - Evaluate uses lldb's watch context, not the REPL's: the REPL answers with console text (`(alloc::vec::Vec<…>) $0 = size=2 {`), the watch context with the value the tree shows;
  - expressions lldb can't evaluate in Rust (it falls back to Objective-C++, and says so) show that message as their value. Rust expressions beyond paths and fields (method calls, arithmetic on Rust types) mostly fail that way: lldb's limit, not ours. **Revisit** with CodeLLDB as a second adapter, which the Debug adapter setting (D-173) can already choose;
  - the window's toolbar is now the kit's `IconBar`, in groups, between hairlines as the Run window's (D-177); its own toolbar widget is gone.
- **Verified:** unit tests (inline values from the function's own line, not another's same-named variable, `counted` not taken for `count`, long values cut; the hovered expression with its dotted path, not a number or an operator); all tests, clippy and the three verifiers; headless runs on a fixture copy: stopped in the test with `tags: size=2`, `todo: {…}` and `count: 2` at the ends of their lines; watches added through the field (`todo.title = "Water plants"`; a missing name's error); Evaluate of `todo.tags`; hovering `tags` in `todo.tags.len()` showing `todo.tags = size=2`; the thread picker.

### D-180 · Debugger, stage 4: the breakpoint popup, View Breakpoints, Run to Cursor, remembered breakpoints
- **What:** ADR 0009's last stage; `docs/workbench.md` (Debugger). The popup and the dialog share one declarative form over a draft breakpoint, applied as it changes (IntelliJ applies live; there's no Cancel). Run to Cursor is a temporary breakpoint (hidden, dropped at the next stop). Breakpoints and watches go in the workspace state, paths relative to the project. The snapshot driver gained `rclick:x,y` (a right click) to drive the popup.
- **Choices:** a right-click on a line without a breakpoint adds one and opens its popup (IntelliJ does the same); a hit count is the adapter's syntax (lldb-dap: a number or `>= n`…), not checked by us; log messages are DAP log points (they print to the Console, `{expr}` evaluated, and don't stop).
- **Verified:** a unit test (the popup's draft applied and resent; More opening the dialog by file then line, temporary ones left out; its checkbox, Remove and Go to Source); all tests, clippy and the three verifiers; headless runs on a fixture copy: the popup from a right-click; a `count == 3` condition set in it and the test run to its end without stopping (the condition reached lldb-dap); View Breakpoints listing it with its condition; Run to Cursor from line 39 stopping at 45, its breakpoint never shown; the breakpoint saved (`src/models.rs`, line 38) and back after a restart.
- **The debugger milestone of ADR 0009 is complete.** Not done: a tab per session (one session at a time); exception breakpoints; attaching to a running process; Set Value; the Debug window's Console has no input (lldb commands).

### D-181 · The run console scrolls like the editor: a read-only editor over the output (user)
- **What (Chris):** "a proper scroll view, as opposed to term style scrolling" for the run logs. The Run window's output is no longer a terminal grid (line-by-line scrolling, no scrollbar) but a read-only `EditorView` over a styled document, so it has the editor's pixel scrolling, momentum, scrollbar and blits, and its selection and Copy.
- **How:** `console.rs`: `Program` (pipes, its own process group, output as chunks with a wake callback) and `ConsoleDoc` (lines and styles; ANSI SGR kept, other escapes dropped, an escape split across chunks reassembled, `\r` rewriting its line, 50,000 lines kept); `ConsoleStyles` hands the editor each row's styles (`LineStyles`), `file:line` links underlined with the terminal's `find_link`. New editor API: `read_only()` (moving, selecting, scrolling and Copy only; typing and edits are declined, so they reach the console's box, which sends them to the program), `take_clicks()` (plain clicks, for links) and `max_scroll_y()`. `oxide-terminal` is back to pty sessions only: D-176's piped `Session` mode, its find and the console row height (D-177) went with it, since the console has its own.
- **A correction to D-178:** the stray `axum-service` that showed "runs outlive the IDE" was very likely **Chris's own**, started from RustRover (its parent was RustRover when the same check found one again here); I killed it then, and again here (PID 95685) before checking its parent. The fix in D-178 still stands on its own (the later run's server, which started and listened, was gone after quitting), but the process checks were wrong: from now on a check kills nothing whose parent isn't the snapshot's own process. The fixture's server can't be run while RustRover's holds port 3000.
- **Verified:** unit tests (styles by stream and ANSI, an escape split across chunks, carriage returns; typing, Backspace and the typed line; the line cap; links only to files that exist, resolved against the run's folder; a program's output, error and exit code through the pipes); all tests, clippy and the three verifiers; headless runs on a fixture copy: the test's run followed to its end in the editor-styled console (the scrollbar, pixel scrolling), and the server's panic in red with its `src/main.rs:29:62` link underlined.

### D-182 · No scrolling past the end in the run log (user)
- **What (Chris):** no overscroll in the run log. The editor scrolls code until its last line reaches the middle of the view; a log shouldn't. `EditorView::no_scroll_past_end()` stops it with the last line at the bottom (and not at all when everything fits). The Run window's console and the Debug window's Console use it; the Debug Console also became read-only (it never meant to take typing).
- **Verified:** a unit test (a log's view ends with its last line at the bottom, code's still goes on to the middle, a short log doesn't scroll); all tests, clippy and the three verifiers. Wheel scrolling can't be driven in a headless snapshot, so the stop itself is checked by the test, not by eye.

### D-183 · A lighter red for standard error (user)
- **What (Chris):** standard error in a lighter red, as in his reference screenshot. `#F1888E`, the solid glyph colour sampled from it (its other reds are anti-aliased edges), replaces `#F75464` in the run console.
- **Verified:** all tests, clippy and the three verifiers; a headless run on a fixture copy with cargo's messages in the new red.

### D-184 · Tidy-up: the title bar's run widget confirmed, the Commit toolbar on `IconBar`, Settings choices as pop-up buttons (user)
- **The title bar's run widget works in a real window** (Chris checked it): clicks reach it, not the window drag. That was D-171's open question; it's closed. The Windows/Linux gap (no title bar there) stays as D-171 says.
- **The Commit window's toolbar** is now the kit's `IconBar` (D-173) in a padded row, as the Run and Debug windows' are; its own copy is gone. All three tool window toolbars share one widget.
- **Settings choices are pop-up buttons** (`view::picker`, D-173) instead of a row of buttons, as IntelliJ's combo boxes: the revisit D-161 left open.
- **Verified:** all tests, clippy and the three verifiers; headless runs on a fixture copy: the Commit window's toolbar; "Check command" as a pop-up button, opened, `cargo check` chosen and OK writing `check_command = "check"` to `settings.toml` (a state folder of its own).

### D-185 · The test runner, IntelliJ's (user)
- **What (Chris):** "exactly as IntelliJ does it", all of: the tree (pass/fail/ignored, times), each test's output and failure with links, Rerun Failed, results on the gutter's ▶, debugging a test from the tree. And progress as tests start and finish: libtest's text format can't show a test as started while tests run in parallel (it prints each line when the test ends), so Chris chose **libtest's JSON events, as RustRover**: `RUSTC_BOOTSTRAP=1` and `-- -Z unstable-options --format json --report-time --show-output` on Cargo test runs. The format is unstable; the reader also takes libtest's plain lines, so a run without JSON still fills the tree (without "running"). **Revisit** if a toolchain refuses the flags or changes the events.
- **Design:** the platform knows tests only as events (`test_runner::TestEvent`: suite started, started, passed, failed, ignored) and a tree; a configuration type says when its values run tests and how to read them (`ConfigType::tests` → a `TestOutput`), how to run just some (`for_tests`) and which test a ▶ is (`test_id`). Rust's are in its run templates (ADR 0011). A test run's tab is the tree (fixed at 340 px wide: **not yet** a splitter) beside the status, a progress strip and the output; selecting a node shows a second console with that node's output. Results for the gutter are kept across runs (a rerun's tab replaces the tree it came from, but other tests keep their marks).
- **Kit:** `IconBar::set_on` (a toggle drawn pressed) for Show Passed and Show Ignored.
- **Verified:** unit tests (the tree built from events, statuses rolled up, failures opening their way, unfinished tests terminated, the summary's wording, hidden passed and ignored rows, collapse all; libtest JSON and plain lines read into events, non-test lines left as output; Cargo test runs given the JSON flags and `RUSTC_BOOTSTRAP`, a plain run not; the values for just some tests; a ▶'s test name from its module path); all tests, clippy and the three verifiers; `cargo test` on this machine's stable 1.98 printing the JSON events with the flags; headless runs on a fixture copy with a passing, a printing, a failing and an ignored test: the tree and status ("Tests failed: 1, passed: 2 of 4 tests"), the red strip, the failing test's own output with its `src/models.rs:59:9` link, the gutter's tick and cross (the ignored test's plain ▶), Rerun Failed Tests running just `counts_wrong` in the same tab, the right-click menu, Go to Source, and Debug from the menu stopping at a breakpoint in the failing test.
- **Not checked by eye:** the spinner while a test runs (the fixture's tests finish within a frame). Times show as "0 ms" for tests that take microseconds, as IntelliJ shows them.

### D-186 · Terminal: tabs drew as missing glyphs; a hairline under its header (user)
- **The bug (Chris):** `git status` in the Terminal showed a box (a missing glyph) before each tab-indented file. alacritty_terminal keeps a `\t` in a tab's first cell, so copying the text keeps the tab; the view drew that character. It now draws (and reads, for links) as a space, and the grid still holds the tab for copying.
- **The header (Chris):** a hairline under the Terminal window's title row, as the Run window has (D-177).
- **Verified:** a unit test (a printed tab stays `\t` in the grid and reads as spaces in the view); all tests, clippy and the three verifiers; a headless run of `git status` in the Terminal on a fixture copy (its tab-indented lines blank before the path, the hairline under the header).

### D-187 · Scrollbars: one component, both axes, shown on overflow, a setting to hide them (user)
- **The question (Chris):** were all panels using the same scroll view? No. The kit `ScrollView` served the Debug panes, the test tree, dialogs, Log, Commit and the Cargo tool window. The editor (and so the Run console), the project tree and the terminal each scrolled on their own: the editor had a vertical bar of its own; the tree and the terminal had none. None showed a horizontal bar.
- **Decided (Chris):** a horizontal bar where content is wider than its view and a vertical one where it's taller, everywhere; each can be turned off, and both default to shown.
- **One component:** `kit::widgets::scrollbars::Scrollbars` (geometry → visible bars, tracks, thumbs, drawing, press to grab or page by 90% of the view, drag, release). Each bar stops short of the other's corner. Widgets turn an axis off with `show`; the Appearance setting **Show scrollbars** (`appearance.scrollbars`, default on) hides them all (`scrollbars::set_shown`, then a full repaint).
- **`Widget::claims(pos)`:** a widget can take a press at a point before its children are hit-tested, so a scroll view's bar works over its content.
- **Kit `ScrollView`:** both axes. The document is at least the view's width and as wide as its content (`width: auto`, `min-width: 100%`), so wide content scrolls sideways. The bottom row is kept out of blits while the horizontal bar shows, as the column already was. Debug Frames/Variables and the test tree now report their widest row's width (variables: the first 2,000 rows) instead of a fixed 100 px.
- **Editor:** a horizontal bar over the bottom of the text when the widest line overflows (`EditorView::horizontal_scrollbar(false)` turns it off). Its row is kept out of every blit and repaints when rows scroll, when one is inserted or removed, and when the bar comes, goes or changes (it's in the view-state snapshot). The vertical thumb follows the setting; the error stripe stays.
- **Project tree:** a vertical bar (rows don't scroll sideways, so no horizontal one yet). Its column is kept out of blits. Row repaints are split at the column, or a row and the full-height column would merge into a whole-view repaint.
- **Terminal:** a vertical bar over the scrollback (history size and display offset), dragged or paged by whole lines; it repaints when output grows the history.
- **Two existing editor damage problems, found by the new verifier steps:**
  - An edit that made the widest line narrower (an undo) clamped `scroll_x` only at draw time, so nothing repainted for the move. It's now clamped where the damage is worked out.
  - A sideways scroll repainted the whole editor: the full-height strip a horizontal blit uncovers merged with the caret's row and the sticky headers. A sideways-only scroll now skips the caret row (the blit moved it) and repaints only the sticky shadow's blurred end. A 1 px sideways scroll went from 77% repainted to 1.9%.
- **Verified:**
  - New steps in editor-spike's verifier: a long line, then 1 px, 1 row and 40 px sideways and 1 px vertical scrolls, a press on the bar, a line typed, and undo until the bar goes.
  - New steps in ui-spike's verifier: a 1 px tree scroll, paging on the bar, and dragging the thumb.
  - All three verifiers: 0 differing pixels.
  - Unit tests: the bars' geometry, grabbing and paging; a `width: 100%` child that measures wider makes the document scroll sideways.
  - A headless snapshot of a fixture copy with a long first line shows the editor's horizontal bar.
  - `editor-spike --verify-partial` prints each step's damage with `OXIDE_VERIFY_DAMAGE=1`.
- **Not done:**
  - The project tree's horizontal scrolling. It would need the tree to lay out and scroll its rows sideways.
  - The terminal has no horizontal bar. Its lines wrap to the width, so there's nothing to scroll.
  - Not tried in a live window: dragging the bars with a real mouse, and toggling the setting.

### D-188 · Rails, header and buttons at IntelliJ's sizes; compact mode (user)
- **What (Chris):** match the side rails, the title section and button sizes to IntelliJ's real values, and add compact mode. **Supersedes D-133's 40 px rails** (a 28 px button plus 6 px padding, chosen to make the chrome even, not taken from IntelliJ).
- **Where the numbers come from:** intellij-community's source, not screenshots. Islands Dark (`ManyIslandsDark.theme.json`) overrides the New UI dark theme (`expUI_dark`), which overrides Darcula (`darcula.theme.json`), which overrides `JBUI.CurrentTheme`'s defaults. In compact mode a key ending in `.compact` replaces its plain one (`LafManagerImpl`). The header heights are constants in `CustomHeader.kt`.

  | | Default | Compact | Key |
  |---|---|---|---|
  | Header | 40 | 32 | `HEADER_HEIGHT_NORMAL` / `_COMPACT` |
  | Stripe button | 37×40 | 32×32 | `StripeToolbar.Button.size` (Islands; Darcula's `size.compact`) |
  | Stripe icon | 20 | 16 | `StripeToolbar.Button.iconSize` |
  | Highlight inset (t, l, b, r) | 5, 5, 5, 2 | 4, 5, 4, 3 | `leftStripeIcon.padding` (mirrored on the right) |
  | Highlight corners | arc 12 | arc 8 | `Button.ToolWindow.arc` |
  | Header buttons, icons | 30, 20 | 26, 16 | `MainToolbar.Button.size`, `iconSize` |
  | Run widget height, button width | 30 | 26 | `RunWidget.toolbarHeight`, `actionButtonWidth` |
  | Run configuration name | 13 | 12 | `configurationSelectorFontSizeOffset.compact` −1 |
  | Island gap | 6 | 4 | `Island.borderWidth` |
  | Island corners | arc 20 | arc 16 | `Island.arc` |
  | Tree rows | 24 | 22 | `Tree.rowHeight` |

  Arcs are diameters (D-134). IntelliJ insets each island by half its border (`IslandsUICustomization`), so a stripe is a button wide and the island starts half a gap further: 40 px from the side (34 compact), 43 px from the top (34 compact).
- **Compact mode:** View ▸ Appearance ▸ Compact Mode, and Settings ▸ Appearance & Behavior ▸ Appearance ▸ Compact mode (`appearance.compact`, off by default). It applies live and is remembered as a setting.
  - `theme::metrics()` holds both sets of sizes. Stripe buttons, the run widget and the project tree read it as they lay out and draw. `Workbench::apply_density` re-applies the header band, stripes, split gaps and island corners.
  - The flag is per thread (the UI thread's), so tests can't change each other's layouts.
- **macOS title bar:** the unified compact toolbar makes the system title bar 40 px, which matches the default header. In compact mode the host removes the toolbar (`platform::set_title_bar`), so the plain title bar fits within 32 px.
- **Verified:**
  - Measured in headless snapshots (1 px = 1 logical px):
    - Default: islands start 40 px from the left and 43 px from the top; the stripe highlight is 30 px wide at x 5.
    - Compact: 34 and 34; the highlight is 24 px wide.
    - Toggling compact mode on and back off restores the default layout exactly.
  - A workbench test checks the stripe's width, the button's size and the island's position in both densities, and the tree row height.
  - fmt, clippy, all tests and the three verifiers pass.
- **Not done:**
  - Other sizes compact mode changes in IntelliJ:
    - tool window headers (ours are 30 px; IntelliJ's `ToolWindow.Header.height` is 41, compact 31);
    - editor tab heights;
    - the status bar's insets and font (−1);
    - list rows;
    - the editor's gutter gaps and line spacing.
  - The status bar stays 27 px (D-149).
  - The project name is still a centred label, not IntelliJ's project widget.
  - **Traffic lights in compact mode:** macOS centres them in its own title bar, under 32 px, not in IntelliJ's 32 px band, so they may sit a pixel or two high. Not checked in a live window.

### D-189 · Tool window titles in bold (user)
- **What (Chris):** make all panel titles bold. Every tool window's header title (Project, Commit, Problems, Run, Debug, Terminal, Cargo…) is one label in the workbench's header, so all of them change; it's now 13 px at weight 600, the weight the declarative `label(..).bold()` uses. The kit `Label` gains `.bold()`.
- **Verified:** a headless snapshot (the Project title bold); fmt, clippy, all tests.

### D-190 · Traffic lights laid out as RustRover's (user)
- **What (Chris):** RustRover's traffic lights sit tighter. They did: OxIDE used an empty unified-compact `NSToolbar` for a 40 px title bar (D-111), and with a toolbar macOS insets and spaces the buttons wider.
- **Now as the JetBrains Runtime does** (`AWTWindow.m`, `setUpCustomTitleBar`):
  - no toolbar;
  - the title bar's container is pinned to the window's top at IntelliJ's header height (40, compact 32);
  - each button is centred vertically, the first `height / 2` from the left and each next one 20 px on, with JBR's constraints keeping them round.
  - Full screen restores AppKit's layout, as JBR does, and the host re-applies it when the density or full screen changes.
  - Supersedes D-188's toolbar switch for compact mode.
- **Measured live** (a window on a fixture copy, `screencapture`): button centres at x 20, 40, 60, y 20 (default), and at 16, 36, 56, y 16 (compact). Those are exactly JBR's positions.
- **Not verified:** this terminal has no Accessibility permission, so I couldn't click or drag in the title bar. Clicks reaching the run widget, dragging the window and double-click to zoom need a check by hand, and so do entering and leaving full screen.

### D-191 · Find and Replace in Files, IntelliJ's popup (user)
- **What (Chris):** a real find and replace interface, like the JetBrains IDEs' Find in Files popup (with a screenshot). It replaces D-116's single-row popup, which sent its results straight to the Find tool window.
- **The popup** (⇧⌘F, and ⇧⌘R for Replace in Files; `find_in_files.rs`; `docs/workbench.md` has the details):
  - the header: title, count, file mask and pin;
  - the query in a new kit `SearchField` (recent searches, Clear, Match Case, Words and Regex inside the field; IntelliJ's `inline/*` icons), plus the replacement with Preserve Case;
  - scope tabs: In Project, Directory, Scope (Open Files or Current File);
  - a virtualized list of matches (the line, the match highlighted, the file and line);
  - a coloured read-only preview of the selected match's file;
  - Open in Find Window (⌘⏎), Replace and Replace All.
- **Choices:**
  - **Navigation:** ↑ ↓ in the field move through the matches, so typing and choosing need no focus change; Enter opens the selected one.
  - **Replacing:** each match is found again in the file's current text, so a file edited since the search still gets the right edit. Edits go through the language-server edit path (`workspace_edit::apply`): open files change in their editor as one undo step each, and the rest change on disk.
  - **Replace All asks first,** because changes on disk are past Undo.
  - **History:** recent searches are kept for the session only.
- **Verified:**
  - Unit tests:
    - background search over files and unsaved text;
    - a row's excerpt and its match, including far along a long line;
    - file masks with exclusions;
    - replacing with `$1` groups, Preserve Case, and only the selected match;
    - the search field's layout.
  - Headless snapshots on fixture copies:
    - the popup on "fetch": 2 matches in `todos.rs` with the preview;
    - Replace mode, ↓ moving the selection and the preview following;
    - Replace All's confirmation, then ListQuery → TodoQuery changed in 3 files on disk, and the popup searched again (nothing left);
    - Enter opening `todos.rs` at the match;
    - ⌘⏎ filling the Find window.
  - fmt, clippy, all tests and the three verifiers.
- **Not done yet:**
  - **Search field:** a multi-line query (IntelliJ's new-line button: matching is line by line), and ⌥C/⌥W/⌥X for the toggles.
  - **Popup controls:**
    - the filter menu (in comments, in strings…);
    - the Module scope;
    - Changed Files and other scopes;
    - "Open results in new tab";
    - moving or resizing the popup.
  - **Results:** showing the replacement in the rows or the preview.
  - **Redraw:** the result list repaints in full on each change (it's about eight rows).

### D-192 · The horizontal scrollbar hides after 2 s (user)
- **What (Chris):** the horizontal scrollbar should hide itself after 2 s.
- **How:**
  - The shared `Scrollbars` shows its horizontal bar only within `H_LINGER` (2 s) of the last `wake_h`, or while its thumb is held. It's hidden until first wanted.
  - **Kit `ScrollView`:** wakes it when the view scrolls sideways.
  - **Editor:** wakes it when the text scrolls sideways (typing past the edge, the trackpad, the bar itself) and when the mouse is within two bar-heights of the bottom of the text.
  - **Hiding:** each owner asks for a repaint of the bar's row when it hides (`h_hides_at`, a timed repaint).
  - **Clicks:** a hidden bar takes none (they go to the content).
  - **Blits:** they keep the bar's row out only while it shows, and the row repaints whenever it changes.
- **Not changed:** the vertical bars, which stay while there's overflow.
- **Not done:** kit scroll views don't show the bar on hover. They only receive mouse moves over their content when a bar claims them, and claiming a hidden bar's row would steal clicks from the content.
- **Verified:**
  - Unit tests: hidden until woken, then shown; a scroll view's bar appears after a sideways scroll.
  - Two new editor-spike verifier steps: 2 s later the bar hides (a frame's timers fire); the mouse near the bottom brings it back. Both have 0 differing pixels.
  - fmt, clippy, all tests and the three verifiers.

### D-193 · A trigram index for Find in Files (user)
- **What (Chris):** "It doesn't feel as fast as JB's"; after the numbers and options, "Real fix please". ADR 0012 has the design and the measurements.
- **The problem, measured:** with no content index, every keystroke re-read every file on one thread: 14–26 ms on this repository, about 5.5 s on the Cargo registry's 110k files (2.3 GB). The best scan of raw bytes on 16 threads still took 1.4 s there: opening the files is the cost.
- **Built:**
  - A new platform crate, `oxide-index`. It holds the trigrams (case-folded ASCII, none across lines), each trigram's file list as varint gaps, a query planner (with `regex-syntax`) turning plain text, whole words or a regex into the trigrams any match needs, and the index: built on every core, updated through an overlay merged when it grows, saved per project and checked against the disk on loading.
  - `IndexService` runs it on its own thread. The workbench starts it with the project's excluded folders, forwards the watcher's changes, and shows "Indexing files" while it builds. Find in Files reads only the candidates (plus open editors' text), on every core.
  - `walk` moved into `oxide-index`, and Search Everywhere uses it there.
- **Measured** (warm disk cache):

  | | Before | After |
  |---|---|---|
  | Registry, rare identifier | 5.5 s | 2.9 ms |
  | Registry, `set_needs_display_in` | 5.4 s | 59 ms |
  | Registry, `fn [a-z]+_damage` | 5.7 s | 27 ms |
  | Registry, `fetch` (5,000-match cap) | 1.1 s | 52 ms |
  | This repository | 4 ms | 0.6–1.6 ms |

  The registry's index takes 1.6–2.0 s to build, holds 123 MB of lists (136 MB on disk), loads in 42 ms, and is checked against the disk in 0.58 s. Peak memory while building is 690 MB.
- **Verified:**
  - Unit tests: trigrams, posting lists, query plans (plain, case-insensitive with Unicode case variants, concatenation, alternation, classes, optional and repeated parts); candidates are a superset of the files that really match; updates, merging and deleted folders; save, load and the check against the disk; the service building, following a change, saving when dropped and loading next time.
  - Snapshots on a fixture copy: the index built on the first run and loaded on the second, with the same results. A file written by another program mid-run was found by Find in Files (watcher → index → search).
  - fmt, clippy, all tests and the three verifiers.
- **Not verified:** a first build from a cold disk (the measurements had the files in the OS cache), and how a project of a few hundred thousand files behaves.

### D-194 · Text fields select: ⌘A, ⇧ and ⌥ moves, the mouse, copy and paste (user)
- **The bug (Chris):** ⌘A did nothing in text fields. `TextInput`, which every one-line field shares, had no selection: just text and a caret. Nor did it take ⌘C, ⌘X or ⌘V, so those went up the responder chain to whatever took them next (the editor, possibly).
- **Now:**
  - **The selection:** `TextInput` has one (`anchor` to `caret`). It handles Select All, ⇧ with the caret moves (character, word with ⌥, line start and end), ⌥← and ⌥→ by word, and ⌥⌫ for the word before.
  - **Replacing it:** typing, deleting, an input method's text and paste replace the selection.
  - **Copy, cut and paste:** they use the system clipboard (`oxide_ui::clipboard`, `arboard` as the editor already does; tests use a stand-in). Pasted line breaks become spaces, since fields are one line. ⌘C with nothing selected is still the field's, so the editor behind it doesn't copy instead.
  - **The mouse:** `TextField`, `SearchField` and `InlineEdit` place the caret on a click, extend on ⇧-click, select by dragging, and select a word on a double-click and everything on a triple-click.
  - **Drawing:** the selection shows in blue, dimmer when the field isn't focused. Find Action, Search Everywhere and tree speed search draw it through `TextInput::paint`.
  - **`InlineEdit`:** in-place rename's own "everything selected" flag is now that same selection.
- **Verified:**
  - Unit tests: select all then type or delete; ⇧ and word moves extending, and plain moves collapsing to the selection's edge; a word selected; copy, cut, one-line paste; ⌘C without a selection.
  - A snapshot of Find in Files: "fetch", ⌘A (the field selected and highlighted), then typing "store" replaced it.
  - fmt, clippy, all tests and the three verifiers.

### D-195 · Find in Files keeps its matches until new ones come (user)
- **What (Chris):** the list shouldn't empty as soon as the query changes, only once results update.
- **Now:** a new search leaves the last one's matches listed. Its first batch of matches replaces them, or, if it finds nothing, the list empties when it ends. A query cleared to nothing empties the list at once. An invalid pattern keeps the list (the field turns red).
- **Shaping:** the result list kept its shaped rows unless the row count fell, which would show stale rows after a swap to a list as long or longer. A generation number, bumped on each replacement, now resets them.
- **Verified:** a unit test (old matches shown until the new ones come; a search finding nothing empties the list when it ends; a bad pattern keeps it); fmt, clippy, all tests.

### D-196 · Find in Files: highlights on the right text, and the popup's border kept (user)
- **The highlights (Chris: right matches, wrong substring marked):**
  - **The bug:** when a search ends its matches are sorted by file, since the threads find them out of order. The list caches each row's shaped text by position, and the sort didn't reset that cache, so a row could keep the text of the match that was there before the sort under the highlight of the one there now. The sort now bumps the list's generation (D-195), so rows are shaped again.
  - **The selection:** after the sort it stays on the first row unless you'd moved off it, instead of following whichever match arrived first.
- **The border (Chris):** the preview's background ran to the popup's edges and covered its 1 px border. The popup now has a pixel of padding.
- **Also:** `Cargo.lock`'s line for `oxide-ui`'s `arboard` dependency (D-194), missed from that commit.
- **Verified:** the unit test now checks that the sort bumps the generation. A snapshot of this repository, typing "update" a letter at a time, has every row's highlight on its match and the border unbroken beside the preview. fmt, clippy, all tests.

### D-197 · Secondary windows; Find and Replace in Files in its own window (user)
- **What (Chris):** IntelliJ's Find and Replace popup is a real window that can be dragged outside the IDE; OxIDE's should be too. ADR 0013 recorded the options. Chris chose real secondary windows, owned stacking (above the IDE's window, not moving with it), and position and size remembered per project.
- **Built:**
  - **Kit (`kit::secondary`):** the main `WidgetTree` keeps secondary windows, each with its own tree. `KitWindow` routes each window's mouse (click counts its own), keys, IME and accessibility to its tree.
  - **Actions:** keymap actions go to that tree's chain, then its window's own, then the delegate, never the main window's widgets. Menu choices go to the window with focus.
  - **Host:** secondary surfaces with their own retained back buffers, scenes and AccessKit adapters, sharing the GPU device, renderer and text system. Windows are made and dropped on request; timed redraws are scheduled per window. The IDE window takes focus back when one closes.
  - **macOS:** a titled window with its title bar and buttons hidden (native corners, shadow and resize edges). It's ordered above the IDE's window when it opens and whenever the IDE's comes forward.
  - **Find and Replace in Files:** the same content in such a window, which fills it and follows its size. The header is a drag area (`drag_window` on a mouse-down). A click back in the IDE closes it unless pinned. Its frame is saved as `windows.find_in_files` in the workspace state. Replace All's confirmation and the recent-searches list open inside it.
  - **Snapshots:** they render secondary windows, each to its own PNG and over the main image. Typed text and clicks inside one go to it.
  - **`OXIDE_START_ACTIONS`:** performs actions once in a live window, for checks without clicking.
- **Verified:**
  - A snapshot: ⌘⇧F, then "fetch" typed into the popup's own window (2 matches, preview).
  - A live window: `OXIDE_START_ACTIONS=ide.findInPath`, then System Events listed two windows of the process. A screen capture showed the popup above the IDE: native corners and shadow, no traffic lights, the field focused.
  - The workspace state round-trips the frame. fmt, clippy, all tests and the three verifiers.
- **Not verified:** this terminal has no Accessibility permission, so it can't click, drag or move windows.
  - **By hand:** dragging by the header and outside the IDE, resizing at the edges, typing and clicking in the window, a click in the IDE closing it, pinned stacking, the frame remembered after a restart, and VoiceOver in the popup.
  - **Other platforms:** Windows and Linux (no decorations, `drag_window`): resizing there needs `drag_resize_window` at the edges, not done.
- **Next on the same mechanism:** Search Everywhere and the Evaluate dialog, which IntelliJ also lets you move.

### D-198 · The Find window looks like an in-window popup: no system corners or shadow (user)
- **What (Chris):** the native window's shadow and rounded corners differed from the in-window popup's; prevent that.
- **Now:**
  - **The window:** popup windows are borderless and transparent, with no system shadow (`with_has_shadow(false)` on macOS). The surface uses a compositing alpha mode (premultiplied, else post-multiplied; the renderer's output is premultiplied).
  - **The look:** the view draws the popup's own: `draw_popup`, the shadow, 6 px corners and 1 px border that `Popup` draws, now shared. It sits inside a transparent margin the size of the shadow (`SHADOW_MARGIN`, 18 px); the window's frame is the popup's plus that margin all round, so the popup is where an in-window one would be.
  - **Resizing:** borderless windows lose macOS's resize edges, so `WindowFrame`, the window's root, resizes from a band around the popup's edges (6 px out, 4 px in), with resize cursors, moving and sizing the native window as the mouse drags.
  - **Redraws:** a secondary window's frames are always whole now, cleared to transparent. Partial repaints would blend over the see-through shadow and darken it, and the window is small. The host's damage and blit handling for them went.
  - **Snapshots:** they blend secondary windows over the main image (premultiplied), so the margin shows the IDE.
- **Verified:**
  - A live window (`OXIDE_START_ACTIONS=ide.findInPath`): a 716 × 596 window for the 680 × 560 popup, and a screen capture shows the popup's small corners and its own shadow, with the editor visible through the margin.
  - A snapshot of "fetch"; a unit test of the resize band (edges, corners, cursors); fmt, clippy, all tests and the three verifiers.
- **Not verified:** resizing by hand (no Accessibility permission here to drag), and how clicks on the shadow's faint pixels behave: macOS may give the window clicks where its pixels aren't fully transparent.
- **Supersedes** D-197's titled window with a hidden title bar.

### D-199 · Find in Files: IntelliJ's window edge, search context, results in tabs, and fixes (user)
- **What (Chris), from a RustRover screenshot:**
  - a hard dark border around the highlight border, and a larger, lighter shadow;
  - the preview's file name on the editor's background, with extra borders left and right;
  - a pin that didn't show its state;
  - a square clear button;
  - no tooltips in the field;
  - no filter options;
  - no "Open results in new tab";
  - an empty entry in recent searches.
- **The window's look:** `draw_framed_popup`. The shadow is wider and lighter (a 20 px blur at 32% opacity, 5 px down, inside a 28 px margin), and the edge is IntelliJ's double line: near-black outside, `#4e5157` inside. In-window popups keep their look.
- **Preview:** the file's name and folder sit on the popup's background under a 1 px hairline; the editor's box below has no border.
- **Pin and filter:** both show their state (highlighted while pinned, or while a filter is on).
- **Search context:** the funnel opens IntelliJ's six contexts.
  - Matches are classified on the search threads, only for files with matches and only when a context is set. `Syntax::classifier` parses the file with its grammar and injections; spans whose capture names start `comment` (or `string`, `character`) are comments (or strings). Files with no grammar are all code.
- **Search field:**
  - **Clear** is the tabs' round close button (hover circle included).
  - **Tooltips:** a secondary window's tree now runs its timers when that window paints (`update` in `window_paint`). Before, its tooltips and other timers only fired on the main window's frames, so tooltips never showed.
- **Results in tabs:**
  - **The popup:** an "Open results in new tab" checkbox in the footer; Open in Find Window is disabled with no matches. The empty list reads "Type search query to find in files" or "Nothing found".
  - **The Find tool window** keeps results in tabs in its header (`TabBar`, closable). A new search replaces the current tab unless it asks for its own.
- **Recent searches:** blank queries aren't kept. I couldn't reproduce an empty entry otherwise; a query of only spaces would have shown as one.
- **Snapshots:** secondary windows are painted on every loop iteration too, so clicks inside them land on laid-out widgets.
- **Verified:**
  - Unit tests: the search context with a stand-in classifier (anywhere, in comments, in strings, except both, except comments); the Find window's tabs (replace, new, select, close).
  - Snapshots on a fixture copy:
    - the popup with the funnel, pin, preview header and footer checkbox;
    - "todo": 58 matches in 8 files anywhere, 2 in 2 files with In Comments chosen from the funnel (both doc comments), the funnel highlighted;
    - the pin highlighted after a click, and "Match Case" shown on hovering Cc.
  - fmt, clippy, all tests and the three verifiers.
- **Not verified:** a live capture of the new edge at 2× (the screen was locked).

### D-200 · Shadows are a real Gaussian blur: corners no longer doubled (user)
- **What (Chris):** the popup window's shadow looked composited at the corners, as if each edge were blurred and layered; he also wanted it a little smaller.
- **Why:** not edges layered (it was one quad). The quad shader faded a shadow by the rounded box's signed distance (`1 - smoothstep(-blur, blur, d)`), which keeps a corner as dark as an edge at the same distance. A real blur is lighter there: the box covers only a quarter of the kernel at a corner, half at an edge.
- **Now:** blurred quads use Evan Wallace's closed form for a Gaussian-blurred rounded rectangle (as GPUI's): exact along x with `erf`, four samples along y. σ is a third of the blur, so the falloff fits the quad's existing margin and an edge stays at half strength. Every shadow benefits: popups, tooltips, sticky headers.
- **Verified:** the popup window's image composited over white and enlarged: a smooth corner falloff, lighter than the edges, no doubling. fmt, clippy, all tests and the three verifiers.

### D-201 · Popup windows as IntelliJ's: the window is the popup, the shadow the system's (user)
- **What (Chris):** the Find window counted its shadow as part of the window, so snapping happened at the shadow's edge. He suggested copying how IntelliJ does it.
- **IntelliJ's way:** its popup windows on macOS are borderless, see-through windows exactly the popup's size, drawn edge to edge with rounded corners. The system's window shadow stays on, and macOS works it out from the window's pixels (their alpha), so it follows the corners.
- **Now the same:** popup windows are borderless and transparent with `has_shadow` on, sized to the popup, with no margin. After a frame at a new size the host calls `invalidateShadow` (`platform::invalidate_shadow`), so the shadow follows the drawn shape. `draw_framed_popup` draws only the double edge (D-199); `WindowFrame`'s margin is 0 and its resize band sits just inside the edges. **Supersedes** D-198's drawn shadow and margin (and D-200's smaller drawn shadow for windows; the Gaussian shader stays for the rest).
- **Verified:** live, the window is 680 × 560, the popup's own size (it was 726 × 606 with the margin). A capture over another app's window shows the rounded corner, the dark edge and the system shadow beneath. fmt, clippy, all tests and the three verifiers.
- **Not verified:**
  - Snapping and dragging by hand.
  - Whether the system shadow traces the 6 px corner exactly: the capture's corner was over a dark window.
  - Windows and Linux: no system shadow on a borderless window there, so popups have none on those platforms for now.
- **Remembered frames:** frames saved since D-198 include the old margin, so the popup may open 28 px larger once.

### D-202 · Popup windows: no drawn dark edge, 8 px corners; the minimap scrolls by whole pixels (user)
- **Popup windows (Chris):** macOS draws a dark outline around a borderless window with a shadow, so ours doubled it. `draw_framed_popup` now draws only the lighter 1 px edge, on corners 2 px rounder than an in-window popup's (8 px, `FRAMED_RADIUS`); content is 1 px in.
- **Minimap flicker (Chris):** the minimap scrolls in proportion to the editor, so its offset was fractional on most frames; its thin blocks (1.5 px tall, a 1 px gap) landed between device pixels and shimmered. Its offset is now snapped to whole device pixels, as the editor's scroll is.
- **Scrolling a very large file (Chris: "pretty bad"):** measured with a new bench step, `OXIDE_BENCH_ACTIONS=scroll:24`, a trackpad's precise scroll through the event path. The editor draws only visible rows, and on this 1× display it held 120 Hz:

  | File | Frames | CPU per frame (mean / p99) |
  |---|---|---|
  | 200,000-line Rust file, minimap on, Page Down | 2,997 in 25 s, 5 dropped | 2.0 / 2.4 ms |
  | Same file, `scroll:24` | 2,398 in 20 s, 3 dropped | 1.0 / 1.3 ms |
  | 20,000 lines of about 1,500 characters (30 MB), `scroll:24` | 1,408 in 12 s, 4 dropped | 1.8 / 2.5 ms |

  The last run had one hitch of 224 ms: 168 ms in the workbench's per-frame work, apparently analysis results being applied. Not reproduced yet: Chris's own case (the file, a Retina display, wheel or trackpad).
- **Typing in big files:** the widest line is recomputed over the whole file after every edit (`longest_line_chars`). Noticed, not changed yet.
- **Verified:** the editor-spike verifier (154 steps, 0 differing pixels); a snapshot of the popup's new edge; fmt, clippy, all tests.

### D-203 · Streamed check diagnostics are coalesced and throttled; stall traces name the slow step
- **The cause of Chris's slow scrolling and caret blink:** found by tracing a 46,600-line file in a copy of `axum-service` with rust-analyzer running. During `cargo check`, rust-analyzer republishes the file's whole diagnostic set after every message: 1,286 sets here, growing to about 2,800 items each. The UI thread handled each one (markers, then UTF-16 → char positions, dedup, the editor's diff), so `analysis.poll` grew to 47, 102, 217, 424, 758, 1,366, then 2,682 ms per wake. That matches Chris's growing 20–90 ms frames and the 2.2 s stall.
- **Fix:**
  - each drain handles only the latest pushed set and the latest pulled set per file (`latest_diagnostics`; a set replaces the earlier ones);
  - pushed sets are shown at most every 250 ms (`PUSHED_EVERY`); held ones wait, and a timer thread wakes the UI to show the last;
  - checked diagnostics are deduplicated with a hash set (it was quadratic).
- **Measured, same file and fresh check:** the largest `analysis.poll` went from 2,682 ms to 17 ms (typically 3–12 ms), at most four times a second. With about 2,800 diagnostics a set still costs about 3 ms to map and 8 ms to show; making that cheaper is left for later.
- **Tracing:** `OXIDE_TRACE_STALLS` now names the slow part: a frame's update or paint over 8 ms by phase, any workbench `will_draw`/`wake` step over 2 ms, and any widget `draw` over 4 ms (`Widget::type_name`).
- **Not verified:**
  - scroll frame rate after the fix: the screen locked mid-session, so windowed benches presented nothing. Before it locked, scrolling the same file between checks held 120 Hz (2,579 frames in 40 s, 1.3 ms mean CPU), apart from the check stalls.
  - whether D-202's minimap snapping cured the flicker on Chris's display.
- **Verified:** a unit test of the coalescing; fmt, clippy, all tests; the three `--verify-partial` verifiers (0 differing pixels).

### D-204 · Inlay hints are looked up by line, not placed for every row drawn
- **Chris:** still laggy after D-203, smooth until rust-analyzer finished, then not, in `oxide-index/src/index.rs` (813 lines, so not about file size).
- **Cause:** `EditorView::display(line)`, called several times for each drawn row, placed **every** inlay hint (a marker lookup plus rope line and column conversions) to find that row's. That's rows × hints rope lookups a frame, and hints arrive only once the server is ready. A profile of scrolling in a window the size of Chris's display (7680×2160, 1×) put about 1,500 of the UI thread's busy samples in rope lookups, all from that scan.
- **Fix:** the hints are indexed by line (`inlays_by_line`, already used to diff them) and kept for the text version they were made for (`inlay_index`). Any edit, in any view, makes a new version and so a new index; new hints clear it.
- **Measured** (Chris's workspace state copied to a temp folder, `index.rs`, a 7680×2120 window, `scroll:±12`):

  | | CPU per frame (mean / p99) | Scene building (mean) | Editor draws over 4 ms |
  |---|---|---|---|
  | Before | 3.52 / 4.40 ms | 3.24 ms | 52 in 60 s |
  | After | 2.01 / 3.43 ms | 1.57 ms | 6 in 60 s |

  In a default-sized window, before and after, it held 120 Hz with about 1.5 ms a frame.
- **Not reproduced:** the lag Chris sees. With Chris's workspace state, the same file, compact mode and rust-analyzer finished, my benches held 120 Hz at 1× both before and after this fix. Untested: a real trackpad's event stream, and a full-size window on the Retina display. The dropped frames in the big window (46 before, 272 after, at low CPU) are waits for the next frame to present, not CPU time.
- **Verified:** a unit test (a row's hints follow an edit); fmt, clippy, all tests; the three `--verify-partial` verifiers (0 differing pixels).

### D-205 · Typing in a 200,000-line file: 60 ms a frame to under 1 ms
- **Chris:** "absolutely blazing performance". Measured with `OXIDE_BENCH_ACTIONS=insertNewline,deleteBackward` in a 203,875-line Rust file (the workbench's `lib.rs` 35 times, no language server) and `sample` profiles.
- **Five fixes, in the order found:**
  1. **The longest line** was recomputed over the whole file after every edit (the keystroke's 36 ms). `oxide-text` now keeps each line's length and a count per length (`LineWidths`, built on first use) and updates only the lines an edit touched. A test checks it against a full rescan after 400 random edits, including CRLF, joins and undo.
  2. **Run markers (▶)** were found by scanning the whole text on the UI thread after every edit (22 ms). Files under 2,000 lines still scan there; bigger ones scan on a worker with a rope snapshot, and the result is used only if it's for the text on screen. `RunMarkers` is split into `find` (plain text in, `Send`) and `mark` (the UI side's configuration types).
  3. **Freeing the old syntax tree** when a parse landed cost 10–80 ms (`ts_tree_delete`). Old trees and layers are now dropped on a background thread (`oxide_syntax::drop_elsewhere`).
  4. **Edits made during a parse** were all replayed by the UI onto every injected layer (17,150 here) when it landed: up to 20 ms. The syntax thread now applies the edits queued meanwhile to the tree it sends, so the UI replays at most the newest few.
  5. **A real bug: the tree was a step ahead of its text.** A document registered with the syntax layer on the same frame as an edit was opened with the current text, then the frame's changes were applied again. The tree's later re-parses then went wrong: here the root went from 4,550 children to 196,869, so every highlight query walked about 200,000 siblings (0.7–1 ms a call, about 1 ms per minimap refresh), and colours could be wrong. It lasted until the file was reopened. Fixed by skipping the changes of documents opened that frame, as the language server side already did (`sent_version`).
- **Also:** the minimap keeps its old blocks when styles change and pulls them again 48 lines a frame, instead of re-highlighting about 240 lines at once on every parse.
- **Measured** (same file, 20 s):

  | | CPU per frame (mean / p99) | Keystroke | `will_draw` | Dropped frames |
  |---|---|---|---|---|
  | Before | 59.8 / 75.9 ms | 35.7 ms | 22.2 ms | 159 of 159 |
  | After | 0.87 / 1.02 ms | 0.04 ms | 0.14 ms | 4 of 2,401 |

- **Left:** applying the runnables of a file with about 2,000 tests (`mark` plus the gutter) takes about 8 ms when typing pauses. The first frame (46 ms) and the first parse landing (11 ms) still have startup costs.
- **No unit test for fix 5:** the workbench's `Syntax::sync` needs a host `Waker`, which tests can't make. Verified in the app: the tree stays at 4,550 root children, and each parse starts from the length before its change.
- **Verified:** unit tests (line widths), fmt, clippy, all tests, the three `--verify-partial` verifiers (0 differing pixels).

### D-206 · Diagnostics conversion, and startup: grammars and fonts made off the critical path
- **Diagnostics** (the rest of D-203): each one is placed with one line lookup (`underline`: the UTF-16 columns to bytes within that line) instead of about ten rope calls, and is copied less: duplicates are found by a hash of the message, not a copy of it, and the editor's diff borrows messages. In-app, a set of about 2,800 now takes about 4.3 ms to show, down from 8.4 ms: placing them went from about 5 ms to 1.1 ms. The duplicate check (2.7 ms: markers, positions, copying each diagnostic) is the biggest part left. Unit test: UTF-16 columns, ranges spanning lines, empty ranges, line ends.
- **Startup**, measured with new `OXIDE_TRACE_STALLS` marks (ms since `main`, Chris's workspace state copied, the OxIDE repo):
  - **Grammars** were compiled on the first frame (Rust's queries take 12.3 ms, Markdown's 2.7 ms). They're now compiled on a `grammars` thread as soon as the workbench makes `Syntax`, which is about 100 ms before the window exists. The first frame's `syntax.sync` went from 20 to 5 ms, and the first paint from 48 to 33–37 ms.
  - **Fonts:** the `TextSystem` (26 ms, mostly font discovery) is built on a `fonts` thread from the moment the host starts, overlapping macOS's launch. The renderer is now ready 2–3 ms after the GPU instead of 28 ms.
  - **Occlusion retry:** in the first second after the window is shown, the host retries an occluded window every 8 ms, not every 100 ms. The first frame is usually painted before macOS calls the window visible. In these runs another wake usually came sooner anyway, so it changed little.
  - **Tried and reverted:** showing the window before setting up the GPU, so that macOS's ~80 ms visibility delay would overlap setup. Showing it costs ~30 ms itself, and the first frame landed no sooner.

  | | First frame on screen |
  |---|---|
  | Before (5 runs) | 261–348 ms |
  | After (5 runs) | 237–251 ms |

  What's left is mostly macOS: about 85–100 ms launching the app before the event loop runs, and about 80 ms before a new window counts as visible.
- **Verified:** fmt, clippy, all tests, the three `--verify-partial` verifiers (0 differing pixels), a headless snapshot (coloured on the first frame).

### D-207 · Run markers: a file's package looked up once, not twice per runnable
- **What:** each ▶ asked for its file's package twice (once for its configuration, once for its test name). Each ask walked up the folders reading every `Cargo.toml` it found, and checked whether `src/lib.rs` exists. Files under 2,000 lines do this on the UI thread after every edit (D-205).
- **Fix:** `oxide-lang-rust`'s `package` and `has_lib` keep their last answer for a second (per thread), keyed by the file or the package folder. A renamed package or a new `lib.rs` shows within a second.
- **Measured** (`mark` for one file):

  | File | Markers | Before | After |
  |---|---|---|---|
  | 46,600 lines in a Cargo package | 128 | 2.94 ms | 0.27 ms |
  | 203,875 lines, no package | 0 | 1.50 ms | 0.07 ms |

- **Verified:** `oxide-lang-rust`'s tests (temporary packages in each test, one cache per thread); fmt, clippy, all tests.

### D-208 · Find in Files: the preview parsed off the UI thread, open editors' text handed over as snapshots
- **Measured** by driving Find in Files in a headless snapshot (`OXIDE_SNAPSHOT_INPUT`, typing `self.t` in the OxIDE repository) with `OXIDE_TRACE_STALLS`:
  - **The preview** parsed and highlighted its whole file on the UI thread each time the selected match moved to another file: 10.2 ms for `CLAUDE.md` (184 lines of Markdown, slow because each paragraph is an injected inline layer), 2–4 ms for a few hundred lines of Rust. It's now parsed on a worker (`Syntax::parse_elsewhere`). Until the parse lands the preview has the editor's interim colours; then it gets `static_styles`, highlighted a row at a time as it's drawn, and its rows repaint (on the wake, `apply_preview_parse`). The 5,000-line limit for colouring the preview is now 100,000, since parsing no longer blocks. The slowest Find in Files step went from 12.1 ms to under 2 ms.
  - **Open editors' text** was copied (`Buffer::text`) every frame while the popup was open, just in case a search started; with a 200,000-line file open that's 8 MB a frame. It's now a map of rope snapshots (O(1) to clone); the search's worker and the preview turn them into text when they need it.
- **Verified:** the snapshot shows the preview coloured after the parse lands; Find in Files' tests; fmt, clippy, all tests.

### D-209 · Parsing a file on opening gives up after 16 ms (supersedes D-077's line limit alone)
- **What:** D-077 parses files up to 5,000 lines on the UI thread when they open, so they're coloured on the first frame, sized for Rust (about 20 ms). Markdown is far slower per line: opening `DECISIONS.md` (2,708 lines) blocked for 108 ms. That's 44 ms for tree-sitter-md's block parse, 9 ms to find its 2,193 inline layers, and the rest parsing them.
- **Fix:** `SyntaxDoc::new_within(…, budget)` gives up once the budget passes. The main parse is cancelled through tree-sitter's progress callback (`parse_until`; the parser is reset after), and the injected layers are checked after finding them and before each one. The workbench passes 16 ms (`PARSE_NOW_BUDGET`, two frames at 120 Hz); a file that doesn't fit goes to the syntax thread like a big one, so its first frame has the interim colours. The 5,000-line limit stays.
- **Measured** (first frame, opening the file):

  | File | Lines | `syntax.sync` before | after |
  |---|---|---|---|
  | `docs/DECISIONS.md` | 2,708 | 107.6 ms | 16.8 ms (then the syntax thread) |
  | `CLAUDE.md` | 184 | 7.0 ms | 6.8 ms |
  | `oxide-index/src/index.rs` | 813 | 4.7 ms | 4.6 ms |
  | `find_in_files.rs` | 2,356 | — | 10.4 ms |

- **Revisit:** a grammar known to be slow could skip the attempt and save those 16 ms.
- **Verified:** a unit test (2,000 Markdown paragraphs give up within 2 ms and return within 50; a small file parses with its inline layers); fmt, clippy, all tests; the three verifiers.

### D-210 · Search Everywhere shapes only the rows in view
- **What:** Search Everywhere and Go to File shaped the text of every result row (title, detail, hint, badge) whenever the results changed, though about a dozen show. Driving Go to File in a headless snapshot on the Cargo registry (110,878 files, typing `lib.rs`), `SearchPopup::draw` took 12.8 and 8.0 ms on those frames.
- **Fix:** rows are shaped when first drawn (`shaped: Vec<Option<Shaped>>`, filled for the visible rows). Same run after: no draw over 4 ms.
- **Tried and reverted:** marking only changed nodes dirty for layout (every layout now calls `set_style` on every node, which makes taffy recompute everything). Measured over a session of opening and closing Find in Files, Go to File and a tool window, the only layout over 0.3 ms was the first one (5.4–5.7 ms, the same with or without the change), so it bought nothing measurable. The first layout's cost (measuring every label for the first time) is part of the first frame's 33 ms.
- **Verified:** the snapshot shows the results drawn; fmt, clippy, all tests, kit-spike's verifier.

### D-211 · Multiple carets and column selection (user)
- **What (Chris, Phase 1's editor completeness):** IntelliJ's multiple carets: ⌥⇧-click, ⌥-drag column selection, Add Selection for Next Occurrence (⌃G), Unselect Occurrence (⌃⇧G), Select All Occurrences (⌃⌘G), Add Carets to Ends of Selected Lines (⌥⇧G), Clone Caret Above/Below (no keys; IntelliJ's macOS gesture is a double ⌥ held with an arrow, not done). An Edit ▸ Multiple Carets submenu has them.
- **Model:** `oxide-text`'s `Buffer` keeps the primary in `sel` (so single-caret code is unchanged) and the others, oldest first, in `extra` with their goal columns. A command runs at each caret in turn (`each_caret`), from the last in the text, with that caret as `sel`; the others are mapped through its splices. All of its edits go into one undo group, which now stores every caret before and after, so undo and redo restore them all. Typing at several carets still merges keystrokes into one step. Carets that overlap (or meet, if one is empty) merge, the newest becoming the primary. Another view's edits and `apply_edits` move the extras too.
- **Editor:** draws every selection, highlights every empty caret's line, and draws the other carets blinking with the primary. Its view state includes the extras, so moving any caret repaints exactly its rows. The one-line-inserted blit is skipped with several carets, since their edits are in several places. Copy, Cut and Paste follow IntelliJ: a line per selection, and a line per caret when pasting as many lines.
- **Whole words:** the next occurrence of a selection that's exactly a word matches whole words only (IntelliJ does this when the search started from a caret).
- **Not yet:** completion, Parameter Info and the input method's preedit act at the primary only; column selection past a line's end clamps to the line rather than placing carets in virtual space; Column Selection Mode (⌘⇧8).
- **Verified:** 10 `oxide-text` tests (typing and undo at three carets, merging, moves and extends, paste per line, next occurrence with whole words and wrapping, all occurrences, line ends, column selection on short lines, another view's edits) and one editor test (the actions, Copy's text, Escape); 25 new editor-spike verifier steps (cloning, moving one char and one row, extending, typing, backspace, a new line at each, undo, Escape, the occurrence actions), 0 differing pixels; fmt, clippy, all tests, the three verifiers.

### D-212 · Code folding, on rows that leave folded lines out (user)
- **What (Chris, Phase 1's editor completeness):** IntelliJ's folding. Collapse (⌘-), Expand (⌘=), Collapse All (⌘⇧-), Expand All (⌘⇧=), in Code ▸ Folding; fold markers in a new gutter column (▸ always on a collapsed fold, ▾ on blocks while the mouse is over the gutter); a `{…}` placeholder that opens on a click.
- **Rows, not lines:** the editor assumed a line per row everywhere. Rows are now lines minus the folded ones (`oxide_text::Folded`, sorted hidden ranges with prefix counts: `row`, `line` and `hidden` are binary searches), and every line↔pixel conversion goes through `row_of` / `line_of_row` / `row_count`. That covers drawing (rows in view, styles pulled a run of consecutive lines at a time), hit-testing, cell lookup, scrolling and revealing, sticky headers, the minimap, the error stripe, change bars, gutter icons and clicks. Soft wrap will need the same map with rows that can be part of a line; this one is lines only.
- **Folds:** a buffer marker over the hidden text (from the end of the first line to the end of the last), so a fold moves with edits; gone when its lines merge into one. The hidden ranges are worked out again per text version and fold change (cached). Nested folds merge into one hidden range.
- **Blocks:** `oxide-syntax`'s `blocks_in(lines)`: nodes of the grammar's scope kinds (sticky headers' blocks) that span lines and start in `lines`, visiting only nodes overlapping them. On the `Scopes` trait, so the workbench and the spike supply it.
- **Caret moves:** the buffer has the hidden ranges (`Buffer::folded`): Up, Down and the page keys go by rows; Left and Right into a fold jump across it. A caret that ends up inside a fold any other way opens it (after commands and events, and when drawing, for carets set from outside).
- **Keys:** ⌘= and ⌘- were the tree's Expand All / Collapse All. Both stay bound; the editor's actions come first, and the tree's handle the key where the editor's don't apply. The gutter is 14 px wider in editors with blocks; editor-spike's ⌘-hover steps moved with it.
- **Not yet:** folding comments, imports and LSP folding ranges (only syntax blocks); the placeholder starting at the `{` rather than at the end of the first line (a multi-line signature folds from its first line); remembering folds per file; soft wrap.
- **Verified:** unit tests for `Folded` (mapping both ways, merging), the buffer's moves over a fold, `blocks_in`, and two editor tests (collapse at the caret, moving over it, nested collapse and expand; Collapse All, typing above a fold, a caret placed inside opening its folds, Expand All); 15 editor-spike verifier steps (collapse, moving over, expand, Collapse All, typing and undo with folds, gutter hover in and out with collapsed and open blocks, Expand All), 0 differing pixels; a snapshot of Collapse All in the app; fmt, clippy, all tests, the three verifiers.

### D-213 · Multiple carets: completion at every caret, virtual space, Column Selection Mode, the ⌥⌥ gesture (user)
- **What (Chris: "the remaining work on multiple carets"):** what D-211 left out.
  - **Completion at every caret:** the accepted item replaces, at each other empty caret, the same prefix typed before it (carets whose text differs keep theirs); a snippet's tab stops stay with the primary, the other carets end after its last stop. Every caret is kept, through markers across the edit (`Buffer::add_carets` puts them back as the oldest).
  - **Virtual space:** a column selection whose column is past a short line's end leaves `Buffer::virtual_col`: those carets draw at the column, and typing pads their lines with spaces first. Any other caret change (a move, a click, another command) ends it. Only empty carets stand in virtual space; a column *selection* beyond a line's end still stops at it.
  - **Column Selection Mode** (⌘⇧8, EditorToggleColumnMode; Edit ▸ Multiple Carets): ⇧-moves grow a block from where it started (⇧⌥ arrows by 4 columns, ⇧⌘ arrows to column 0 or the line's end); a plain drag selects columns, ⌥-drag then selects normally. The menu has no tick mark for it yet (menus don't show checked states).
  - **⌥⌥ gesture:** ⌥ tapped alone, then pressed again within 400 ms and held: ↑ / ↓ clone the caret above / below, repeating while held (`DoubleAlt` in `KitWindow`, beside ⇧⇧).
  - **Left as IntelliJ has it:** Parameter Info follows the primary; the input method's composition shows at the primary and commits at every caret.
- **Verified:** tests (padding at a virtual column; completion at matching carets only, every caret kept; Column Selection Mode's block, then ordinary selections; the ⌥⌥ arming timing); 6 editor-spike verifier steps (the mode, its block a row and a column at a time, to a line end, past short lines, Escape), 0 differing pixels; fmt, clippy, all tests, the three verifiers.

### D-214 · Folding: from the body, comments and imports, language server ranges, remembered per file (user)
- **What (Chris: "the remaining work on … folding"):** what D-212 left out.
  - **From the body:** a scope kind's block folds from its `body` field's line (tree-sitter's usual field name: Rust's functions, impls, modules, structs, traits), so `fn f(\n a,\n) {` keeps its signature and folds from the `{`. Without a body, the node itself. Collapse (⌘-) also picks the block whose signature the caret is on.
  - **Comments and imports:** `Grammar::with_folds(kinds, runs)`: kinds that fold on their own, and kinds whose nodes on consecutive lines fold as one run (the run starts where the previous sibling isn't one; a blank line breaks it). Rust contributes `block_comment`, and runs of `line_comment` (doc comments included) and `use_declaration`. The placeholder shows the last line only if it's a closing delimiter (no letters or digits).
  - **Language server ranges:** `textDocument/foldingRange` (`lineFoldingOnly`), asked for the active document once per version, one request at a time, once the server is quiescent; applied only for the version on screen. They add folds starting on lines the syntax tree has none for (rust-analyzer's argument lists, match arms, regions).
  - **Remembered per file:** the workbench keeps each file's collapsed (first, last) lines, updated when an editor's folds change, saved in the project's workspace state (`folds`, the latest 300 files still there). Reopening a file collapses them again once its blocks are known (polled every 50 ms for up to 30 s while a parse is coming), only those still matching a block.
- **Note:** the code landed in commit 362a968 without these docs (a docs script failed after the commit had been chained on separate lines); they followed in the next commit.
- **Verified:** tests (`blocks_in` from bodies, comment and import runs broken by a blank line, block comments; remembered folds applying only where blocks match; server ranges merged; the folding range decoding; the workspace state round trip with folds); a snapshot of Collapse All on `oxide-index/src/index.rs` (module docs, imports, doc comments, structs, functions, the impl and the tests module folded); fmt, clippy, all tests, the three verifiers.

### D-215 · Rendered doc comments, on a row map that generalises folds (user)
- **What (Chris: "switch between display and edit view for docblocks"):** IntelliJ's Toggle Rendered View (⌃⌥Q, ToggleRenderedDocPresentation) and Render All Doc Comments (View menu); a pencil on a rendered comment's first row and, while the mouse is over the gutter, a book on raw ones, to toggle with a click. Rendered: the comment's Markdown formatted in place (prose in the UI font, wrapped to the editor's width at the comment's indent, list items hanging; inline styles and links; code blocks coloured on a darker background; rules).
- **Row map:** `Folded` (D-212) now holds regions: a line taking `1 + extra` rows that hides the `hide` lines after it, opaque or not. A fold is `extra` 0; a rendered comment hides its other lines and takes as many rows as its rendering (`locate(row)` gives the line and which of its rows). Regions that start inside another merge, as nested folds did. Every row conversion (D-212) works unchanged; the drawing loop draws a rendered comment's rows where its lines would be. The cache key adds the wrap width.
- **Carets:** the buffer's moves go round opaque regions (Up/Down to the row past, Left/Right across); a caret that ends up inside one (a search, a go-to, a click elsewhere landing there) shows it as text, as folds open. Clicks on rendered rows don't place a caret: they follow a link if one is under them (web links open; others say they can't be followed).
- **Where comments come from:** `Grammar::with_doc_comments(prefixes)` (Rust: `///`, `//!`; a prefix followed by its own last character, `////`, isn't one), found by text, so no parse is needed; `Scopes::doc_blocks_in` gives each run whole with its Markdown.
- **Markdown → rows:** `render_rows` reuses the hover popup's parser (pulldown-cmark): wrapped at spaces by character count (prose is in the narrower UI font, so it always fits), a row per code line (not wrapped), a blank row between blocks except list items. Gaps between styled spans (the space a soft break becomes) get the prose font too, or the editor's wider one showed as double spaces.
- **Icons:** `docRead.svg` and `docEdit.svg` are OxIDE's own (noted in the icons README), not IntelliJ's.
- **Not yet:** a setting to render doc comments by default; remembering which are rendered; following intra-doc links (`[x](crate::y)`) to their symbol; images and tables in Markdown.
- **Verified:** tests (the row map with a rendered region and a fold; the buffer going round it; Markdown rows: wrapping, bullets, code, bold; the editor: rendering at the caret, the caret leaving it, Up/Down over it, toggling from the item's line, Render All, a caret placed inside showing it as text); 9 editor-spike verifier steps (render, moves over it, the gutter's book and pencil with the mouse coming and going, back to text, all and none), 0 differing pixels; snapshots of `oxide-index/src/index.rs` with every doc comment rendered; fmt, clippy, all tests, the three verifiers.

### D-216 · Fold chips and rendered doc comments as RustRover's (user)
- **Chris:** "Folding in RR includes the braces as well and uses 3 dots" (a screenshot: `-> AppResult<Json<Todo>> {...}`), and a recording of RustRover rendering a `/** … */` comment: "the docblock -> documentation action looks wrong".
- **Fold chip:** one chip holds the folded part: the opening delimiter ending the first line (`{`, `(`, `[`; the line's text is clipped before it), three dots, and the last line when it's only closing delimiters. `{...}`, `/** ...*/`; a run of comments or imports shows `...`. A click on the chip (from its delimiter) opens the fold.
- **Block doc comments:** `Grammar::with_doc_block_comments(&[(open, close)])`; Rust contributes `/** */` and `/*! */`. An opener followed by its own last character (`/***`) or straight by its closer (`/**/`) isn't one. A block found from any line inside it (looking up to 200 lines back for its opener); an unclosed one (or over 5,000 lines) isn't rendered. Its Markdown: the text between the delimiters, each line's leading `*` and one space dropped, blank lines at either end trimmed. The recording's comment was `/** */`, which D-215 didn't recognise, so it couldn't render at all.
- **Rendered look:** from the recording: a guide bar (2 px, muted blue) where the comment starts, the text two columns after it, in the muted green of doc comments (`#6f9a7c`) rather than the popup's grey; the raw comment's gutter icon is now lines of text (still OxIDE's own drawing), the rendered one's a pencil.
- **Verified:** a test of doc comments by prefix and by block (`////` and `/***/` left out; found from a line inside); snapshots of a file like the recording's (a `/** */` and a `///` comment rendered; the same file collapsed: `{...}` chips, `/** ...*/`); fmt, clippy, all tests, the three verifiers.

### D-217 · Soft wrap, on the row map (user)
- **What (Chris: "do 1-3", soft wrap first):** View ▸ Soft-Wrap per editor, and the setting `editor.soft_wrap_files` (IntelliJ's "Soft-wrap these files", default `*.md; *.txt; *.rst; *.adoc`) for files that open wrapped.
- **Breaks:** `oxide_text::wrap_line`: greedy, at the last space that fits (after it, so the space ends the row), mid-word when a word is longer than the row; tabs to their stops; later rows indented to the line's indent (at most half the width). By character columns: inlay hints and wide characters aren't measured, so a row with hints can run past the edge (clipped).
- **Kept per line:** `WrapMap` holds each line's indent and break columns. A new width works them out again, reading only lines longer than it (from the buffer's kept line lengths, D-205); an edit re-breaks only the lines it touched, from a dirty range the buffer keeps for wrap (`take_wrap_dirty`, grown by every splice and by other views' edits, as the damage range is), splicing them in with the line count's change. A line with tabs whose character count is under the width isn't looked at (it could be wider): noted.
- **Rows:** each wrapped line is a row map region (D-215) with its breaks as `extra` rows; a fold's first line keeps its wrapped rows (regions on one line merge with the larger `extra`). `Folded` carries the map, so the buffer's Up/Down go by rows with a column within the row (to the row's last column, not into the next). Drawing shifts the shaped line left to the row's first column and clips to the row; selections, matches, squiggles, hints and fold chips follow. Numbers on first rows only; `row_rect` covers a line's rows; `char_rect`, `hit` and revealing the caret use the caret's row.
- **Damage:** the view state has the row count; an edit that changes a line's rows without changing the line count repaints from the edited line down, and the one-line blit is used only when rows change with lines. The wrap syncs before and after each command or event, so typing doesn't repaint everything; a change from elsewhere (another view) repaints the next frame.
- **Measured:** turning it on and typing in a 203,875-line file: no step over the stall thresholds (only the first frame).
- **Verified:** tests (breaks at spaces, indents, mid-word; the map's rows; the editor: a 300-column line over several rows, Down through its rows then the next line, the caret's rect a row down, typing adding rows, off again); 12 editor-spike verifier steps (on, a row and a character at a time through a wrapped line, typing that adds a row, undo, off), 0 differing pixels; fmt, clippy, all tests, the three verifiers.

### D-218 · File Structure popup and Structure tool window (user)
- **What (Chris: "do 1-3"):** IntelliJ's File Structure popup (⌘F12, FileStructurePopup) and Structure tool window (left, ⌘7).
- **Symbols from the syntax tree,** not the language server: the same ones breadcrumbs use (`Syntax::symbol_children`, nested; the languages' symbol icons), so it's instant, works before the server's ready and for files it doesn't serve. Capped at 8 deep and 5,000 symbols. The server's document symbols (types, detail) could be merged in later.
- **The tree:** the project tree's `TreeView` with four additions: an icon per node, opening any node by id (Enter on a node with children goes to it rather than expanding; the chevron still expands), the root's detail text, and `select_node` (expanding its ancestors). The popup is an overlay (`Popup`, 520 × 440, centred near the top), its tree focused for speed search; Escape (through the workbench) and a click outside close it, Enter goes to the symbol and closes it. The tool window rebuilds when the active file or its text changes (at most every 250 ms, only while it's shown) and selects the symbol around the caret.
- **Icon:** the tool window's stripe icon (`toolWindowStructure.svg`) is OxIDE's own.
- **Not yet:** filtering the popup's tree as you type (speed search jumps to matches, as the project tree's does); sorting and the tool window's toolbar (sort alphabetically, show fields, autoscroll options); inherited members.
- **Verified:** a `TreeView` test (selecting a node expands its parent; Enter opens a node with children through `on_open_node`); snapshots of the popup and the tool window on `oxide-index/src/index.rs`, and of navigating with the popup (three rows down, Enter: the caret at `const DEAD`, the popup closed); fmt, clippy, all tests, the three verifiers.

### D-219 · Local History (user)
- **What (Chris: "do 1-3", the third):** IntelliJ's Local History: File ▸ Local History ▸ Show History (compare a revision with the file, in the diff viewer) and Revert to Revision… (the editor's text replaced by it, one undo step). A popup lists the active file's revisions, newest first: when (as the Git log shows it, in local time) and why (`Opened`, `Saved`).
- **When a revision is kept:** when a file's editor first sees its saved text, and whenever it's saved, however (⌘S, autosave on switching apps, closing a tab, quitting): the workbench watches each editor's saved hash each frame. A text equal to the file's last revision isn't kept again; texts over 4 MB aren't kept. Changes made outside OxIDE are kept when an editor reloads them (its saved hash changes), not otherwise; IntelliJ's labels, external-change events and directory history are not done.
- **Stored:** in the project's state folder: `history/log.jsonl` (a JSON line per revision: path, time, hash, label; appended) and `history/blobs/` (each distinct text once, named by its hash). Revisions older than five days (IntelliJ's default is five working days) go when the project opens, with the texts nothing else uses. Own design, not IntelliJ's storage. Without a state folder (headless snapshots) it's kept in memory.
- **Local time:** `oxide_ui::local_utc_offset()` (macOS: `NSTimeZone`); elsewhere UTC for now. `oxide_git::when` (the Git log's "Today 14:02") is now a free function so history uses it too.
- **Verified:** a test of the store (the same text kept once, newest first, reopened, an old revision and its text dropped, in memory); snapshots in a temporary copy with its own state folder: typing and saving twice gives Opened, Saved, Saved; Show History on the oldest opens the diff (`Local History: Today 18:14` against the file); Revert to Revision on it restores the text with a notice; fmt, clippy, all tests, the three verifiers.

### D-220 · Left split tool windows: two groups sharing the left column (user)
- **What (Chris):** IntelliJ's left stripe has two groups of buttons, a divider between (Project, Commit… then Structure, Bookmarks…); a tool window from the second group shows in the same column as the first, as a second panel under it. "I don't expect the other icons + panels to be created now, just that split behaviour", with the animations kept.
- **How:** a fourth docking area, `Anchor::LeftSplit` (Structure moves there). The left column is a vertical split: the left area over the left split one, the lower one sized (320 px at first, draggable, remembered as the area's size). The split widget gained hiding its *other* pane (`set_flex_visible`): the sized one then fills the split, growing to it on the same spring (and shrinking back when the other returns), its size kept. So: the column (the horizontal split) slides in when the first of its two opens and out when the last closes, already holding what it'll show; while it shows, the second slides in under the first, or the first over the second, and either closing lets the other grow to fill. Hide All Tool Windows slides the column out with both in it.
- **Stripe:** the left split buttons follow the left ones after a 1 px line (`theme::BORDER`, 9 px in from each side, 4 px above and below).
- **State:** the remembered layout has four areas (an older file's fourth is empty).
- **Not done:** moving a tool window between groups (IntelliJ's drag or Move To), the right side's split group, Bookmarks and the other tool windows of the second group.
- **Verified:** a split test (the other pane hides: the sized one grows upward smoothly to fill, keeps its size, comes back to it with the gap; without animation too); a workbench test (Structure under Project; Project closes and Structure fills the column; Project back over it at 320 px; both closed: the column goes; Structure alone slides in filling it; Hide All); snapshots of both, Structure alone, and the stripe's divider; fmt, clippy, all tests, the three verifiers.

### D-221 · The left split opens at half the column (user)
- **What (Chris):** "make the default opening distance 50% of the column, so that the panels are equal heights" (D-220 opened it at 320 px).
- **How:** the workbench keeps the left split's pane at half the column, less the gap (whole px; an odd height gives the top panel the spare pixel), set before it opens and each frame (so it follows the window's height), until the pane's size differs from what it set: the divider was dragged, and from then on that height is the user's, remembered as before. Half isn't saved, so a project opens at half again. A remembered 320 (D-220's default, saved for every project since) is read as half.
- **Verified:** the workbench test (equal halves within a pixel, not saved; dragged to 200: kept and saved); a snapshot of Project over Structure in equal halves; fmt, clippy, all tests, the three verifiers.

### D-222 · The left split keeps its share of the column (user)
- **What (Chris):** "When a column resizes can you also make sure that the panels within it resize so they keep the same percentage?" Supersedes D-221's fixed height after a drag.
- **How:** the workbench keeps the lower panel's share of the column (less the gap), half at first. Each frame (and before the column opens) it sets the pane to that share of the column's height, rounded to whole px; when the pane's size isn't what it last set, the divider was dragged, and the new share is that size over the height it had then (kept between 5% and 95%). The share only changes on a drag, so rounding never drifts. Remembered as the share (the area's saved size, 0 to 1); a saved height from D-220/D-221 (over 1) goes back to half.
- **Verified:** the workbench test (half; dragged to a quarter: saved as its share; at window heights of 1000 and 600 px the lower panel stays a quarter, to the pixel's rounding, and the upper takes the rest); fmt, clippy, all tests, the three verifiers.

### D-223 · Blurred headers and feet on tool windows (experiment) (user)
- **What (Chris):** "add my blurred header to panels other than the main editor", and as an experiment, blur the bottom too while there's content beyond it. The blur was parked in kit-spike (D-140), so this is its first use in the app; I read "other than the main editor" as the tool windows, with the editor unchanged.
- **Where:** tool windows whose body is a `TreeView`: Project and Structure. The others (Problems' list, Commit, Terminal, Run, …) keep a plain header: each needs its own content inset first.
- **Renderer:** `Backdrop::from_bottom` (`Panel::backdrop_from_bottom`) flips the mask: strongest at the bottom edge, the same t² curve, tint and overlay. A GPU test checks the overlay is full at the bottom row and absent at the top.
- **Tree view:** `set_inset_top` (rows start below a header laid over the view and scroll under it; the search field sits below it; the scrollbar's track starts below it; hit-testing skips it), `set_inset_bottom` (a row scrolled into view clears a footer; the end of the rows is unchanged, so the last row reaches the bottom when the foot has gone) and `more_below`.
- **Workbench:** the header becomes an absolutely positioned overlay, drawn after the body, with kit-spike's blur (radius 16, the islands' colour at 0.6, overlay at 0.25); a 28 px foot with the blur upside down shows while `more_below`, checked each frame.
- **Damage:** the scrollbar's column was repainted full height on each scroll; with blur strips at both ends it overlapped them (and the bands the blit carries their blurred pixels into), so everything merged into one panel-sized rect and the blit was wasted (19.7% of the verifier's window per 1 px scroll). Now a scroll repaints the column only between the insets (plus the carried band), since the blit repaints both strips whole anyway: 2.1%. A selection change right next to a strip still merges with it (two key steps repaint the panel).
- **Verified:** a tree view test (insets: nothing under the header, the first row below it; a row scrolled into view clears the footer; the end; back up under the header); the GPU test; editor-spike's Project panel has the same header and foot, with 9 new verifier steps (expand all; 1 px, 7 px, −3 px and 5.3 rows under the header; a click near the foot; Down, Down past the foot; Up to the header), 0 differing pixels; app snapshots of Project and Structure scrolled under both; fmt, clippy, all tests, the three verifiers.

### D-224 · The tool windows' foot blur fades, under a sharp scrollbar (user)
- **What (Chris):** "For the bottom fade can we have that fade in as it becomes visible", and "The scrollbar is also being blurred, can we have that appear above the blur?"
- **Fade:** `Backdrop::strength` (0 to 1) scales the blur's level, the tint and the overlay together; at 0 the content shows as it was (a GPU test). The foot fades in over 0.2 s when rows come to run on below it and out when they reach their end, eased (smoothstep). It's stepped in `update` by frame time, not by the clock in `draw`, so a partial and a full render of the same moment match (the verifiers rely on that). New rows or a new size (no event to animate from) set it at once.
- **Scrollbar:** the foot was a panel laid over the tree, so it blurred the tree's scrollbar with the rows. Now the tree view draws the foot itself (`TreeView::set_foot`): rows, then the foot's blur, then the scrollbar, sharp over it. The header stays a panel over the tree; the scrollbar's track already starts below it.
- **Kit:** `Widget::backdrop_area(frame)` (default: the whole frame when `backdrop()`): a widget that blurs only a strip of itself reports that strip, so damage widening and scroll blits treat only the strip as blurred, and only while the foot shows or is fading in. The scrollbar's column on a scroll is now trimmed at the bottom only while the foot shows (otherwise nothing would repaint the thumb there).
- **Verified:** a tree test (the foot there at once with more below, only its strip blurred; half-way after 0.1 s at the end; gone, nothing blurred; back in 0.2 s at 120 Hz); the GPU test at strength 0; editor-spike's Project panel switched to the tree's own foot, with 4 new verifier steps (to the end, the foot caught fading out; faded out; 1 px back up, fading in; faded in), 0 differing pixels, and the earlier keyboard steps now repaint 3.2% instead of 19.7%. An app snapshot shows the foot blurring the row under the selection; I didn't catch a frame with the thumb inside the foot's 28 px, so the bar over it is by drawing order, not seen.

### D-225 · Fix: a tree's foot blur smeared up the rows during wheel momentum (user)
- **Seen (Chris, a screenshot of the Structure tool window):** blurred rows in the middle of the list after scrolling; Chris guessed the animation.
- **Cause:** a scroll blit carries a backdrop's blurred pixels, and `WidgetTree::scroll_rect` repaints the band they land on for every backdrop it knows (`backdrop_frames`). But a widget is borrowed out of the tree while its own event or `update` runs, so when the tree view scrolled itself during wheel momentum (`update`), the tree couldn't see the tree view's own foot (D-224) and the band was left blurred; each frame carried it further up. The header is another widget, so it was always seen.
- **Fix:** the tree view repaints its foot and the band the blit carries it into itself, whenever it blits while the foot shows or is fading. (Any widget that blurs part of itself and scrolls must do the same; noted on `backdrop_area`'s user.)
- **Why the verifier missed it:** its steps scrolled precisely, then ran the animation to the end before painting, while the app paints every frame of momentum. New editor-spike steps paint each frame: a wheel notch down near the end (the foot fading out while the rows move) and one back up (fading in), 30 frames each. Before the fix the first momentum frame differed by 1,156 pixels and it never healed (3,931 by the end); now all 77 Project steps match with 0 differing pixels.
- **Verified:** fmt, clippy, all tests, the three verifiers.

### D-226 · The foot fades with the scroll left, not on a timer (user)
- **What (Chris):** "Instead of an eased boolean animation, why not instead fade out as a percentage of its remaining height left to scroll." Supersedes D-224's 0.2 s fade (the scrollbar over the foot stays).
- **How:** the foot's strength is `(max_scroll − scroll) / height`, clamped to 0..1: full while at least its 28 px are left to scroll, linear over the last 28, nothing at the end. No animation, no state: it follows the scroll exactly, both ways, and new rows or a new size need no special case. A blit repaints the foot when it showed before the scroll or after it (its strength changed with the scroll); `backdrop_area` reports the strip while the strength is above 0.
- **Verified:** a tree test (full with 20 of 20 px left, 0.75 at 15, 0.25 at 5, nothing at the end and no strip blurred); editor-spike steps replacing D-224's fade steps: to the end, then 3, 11 and 20 px back, 6 and 1 px on, to the end again, 1 px back up, plus D-225's 60 painted frames of momentum near the end; all 0 differing pixels; fmt, clippy, all tests, the three verifiers.

### D-227 · The blur behind a setting, a hairline by default; trees scroll sideways (user)
- **What (Chris):** "add a setting to enable it though, otherwise just have a hairline border separating on scroll of y > 0", and "when I shrunk the left hand column the x scrollbar doesn't appear during resize for project or structure".
- **Setting:** Settings ▸ Appearance ▸ "Blur the edges of tool windows' content (experimental)", `appearance.blur_panel_edges`, off by default, applied live. Off: the header stays over the tree (same layout either way) but opaque, and the tree draws a 1 px hairline (`theme::BORDER`) under it while scrolled down (`TreeView::set_top_hairline`); no foot. On: D-223 to D-226's blurred header and foot.
- **An opaque panel over content needs its own layer:** the renderer draws a layer's quads, then its glyphs, so the rows' text drew over the header's background (the blur hid this: a backdrop always starts a layer). `Panel::over_content` (`layer`) starts a new layer before drawing. Found by the verifier: rows showed through the header.
- **Hairline damage:** under an opaque header nothing is carried, so the tree's blits start below the header and the hairline's row, which repaints on each scroll (split at the scrollbar's column, so the two don't merge into the whole panel).
- **Sideways:** trees had no horizontal scrolling (D-187: vertical only), so there was no x bar to show. Now `scroll_x`: the content's width is the widest row drawn so far (only grows, so a vertical scroll never has to clamp `scroll_x` under a blit; a new tree starts it again), sideways scroll events and the bar's thumb move it (the rows repaint, no blit), the selection highlight stays full width, and the bar shows as the editor's does (D-192): while scrolling sideways, with the mouse near the bottom, and (Chris's case) on a resize that leaves rows wider than the view; not on the first draw, else it flashed at startup whenever a row (the root's path) is wider than the panel. The bar's row stays out of vertical blits.
- **The scrollbar column's trims, made exact:** a blurred strip repaints full width merged with either the band a blit carries it into (while `|dy|` is within its height) or the strip the move exposes beside it; the column now skips exactly what those cover, and the x bar's row. A jump larger than the strip (to the top) left the column unrepainted before (found by the verifier, which also showed the old rule skipped a few rows of column on big jumps under the foot).
- **Verified:** a tree test (rows wider than a 60 px view: no bar on the first draw; a sideways scroll stops at the edge, whole px; the bar shows; a wider view brings it back to 0); 13 new editor-spike steps (narrower: the x bar shows; 7, 1, −3 px sideways; 1 px down and 24 px up with the x bar; the opaque header; 1, 7, −3 px, to the top, 1 px down, 5.3 rows, back to the top), all Project steps 0 differing pixels; app snapshots: the default (opaque header, hairline once scrolled) and the setting on (blurred) from a settings file in a temporary state folder; fmt, clippy, all tests, the three verifiers. Not seen live: the x bar during a real drag of the divider (the snapshot driver can't drag), covered by the resize step and test.

### D-228 · A fainter hairline under tool window headers (user)
- **What (Chris):** "Can we have the hairline be much more faint please. Same colour as the gutter divider in editor." The tree's hairline under an opaque header (D-227) is now `theme::SHELL` (#26282b), the editor's gutter hairline (D-163), instead of `theme::BORDER` (#515658).
- **Verified:** a snapshot of the Project tree scrolled; fmt, clippy, all tests, the three verifiers.

### D-229 · Indent guides in trees, as a setting (user)
- **What (Chris):** "For tree views can we also get an option in settings to enable indent (vertical) lines." Settings ▸ Appearance ▸ "Show indent guides in trees" (`appearance.tree_indent_guides`), off by default (IntelliJ's trees have none by default), applied live to every tool window's `TreeView` (Project, Structure).
- **How:** `TreeView::set_indent_guides`: each row draws a 1 px line per ancestor, centred under that ancestor's chevron (whole device px), so the lines run down through each level's children. Drawn before the selection highlight, so it covers them; they scroll with the rows (sideways too), so blits carry them correctly. Colour `#313337`, a little above the panel's `#1b1c1e`, as faint as the hairlines (D-228). The File Structure popup's tree doesn't take the setting yet.
- **Verified:** a tree test (off by default; a change reported once; one line per ancestor: 9 for the sample's rows); editor-spike steps (guides on, 1 px down, 5 px sideways), 0 differing pixels; a snapshot of the Project tree expanded with them on (from a settings file in a temporary state folder); fmt, clippy, all tests, the three verifiers.

### D-230 · Clipped rows shown in full; tab tooltips and the tab menu (user)
- **What (Chris, with a recording of RustRover):** a project row wider than the list shows in full after hovering a second, "escaping the bounds of the scrollview"; editor tabs should show the full path on hover; and a context menu on right-clicking a tab.
- **Expandable rows:** kit-level, so any widget can offer one: `Widget::expansion(pos) -> Option<Expansion>` (a key for the item, the rect to draw at, background, icon, styled text). The tree tracks it beside tooltips (D-164): pending for a second's rest (Chris's "1s"; tooltips are 0.6 s), then an overlay at the rect (`Placement::At`) that draws the row again in full, past the view's edge onto whatever's beside it. The overlay isn't hit-testable (`Widget::hit_testable`, new; hit-testing skips such overlays), so the row keeps the hover and takes clicks; moving within the row keeps it, moving off, a click, a key or a scroll closes it. `TreeView` offers one when a row's label (plus 8 px) runs past its right edge: from just before the icon (or the view's left edge) to the label's end, on the panel's colour or the selection's (as drawn last: focused or not). Not done: IntelliJ also expands rows clipped on the left (scrolled sideways), and other lists (Problems, popups) don't offer it yet.
- **Tab tooltips:** `TabItem::tooltip`; editor tabs set it to the file's path, the home folder as `~`. Through the kit's tooltips, so they wait 0.6 s.
- **Tab menu:** `TabBar::on_menu` (a right-click, which doesn't select the tab) queues `TabRequest::Menu`; the workbench shows a popup list (`status::Choices`) at the click: Close (⌘W), Close Other Tabs, Close All Tabs, Close Tabs to the Left, Close Tabs to the Right (each only when it applies), Split Right, Split Down, Copy Absolute Path, Copy Path From Project Root, Reveal in Finder (`oxide_ui::reveal_in_file_manager`: `open -R` on macOS, `explorer /select,` on Windows, the containing folder with `xdg-open` elsewhere). Closing saves as closing a tab always does (D-076). The popup list has no separators yet, so the groups run together. Not done: IntelliJ's Pin Tab, Close Unmodified, Open In ▸, Select In….
- **Verified:** tests: a clipped row (the root in a 70 px view) gives an expansion past the edge; it doesn't show before the rest, shows after a second, lets the mouse through to the row, stays while moving within the row, and closes on a scroll; a wide view gives none; a tab's tooltip and a right-click asking for its menu without selecting; the tab menu's closes (to the left, to the right, others, the tab) and the path tooltip; snapshots of the menu on a tab and of a long file name's row shown in full over the editor; fmt, clippy, all tests, the three verifiers.

### D-231 · A context menu widget, IntelliJ's; the tab menu on it (user)
- **What (Chris, a screenshot of RustRover's tab menu):** the tab menu should be IntelliJ's. D-230's was a popup list (`status::Choices`): no separators, icons column, submenus or disabled rows.
- **`ContextMenu` (kit):** an overlay drawn as the in-window popups (`draw_popup`), 24 px rows: a 16 px icon column (rows without icons keep the text aligned), the title, keys right-aligned in the secondary colour, a chevron for submenus; 9 px separators (a line inset 12 px); disabled rows muted. Highlight `#2e436e`, inset 6 px, rounded 4. The mouse (moving or dragging) and ↑↓ move the highlight past separators and disabled rows; hovering a submenu row, or →, opens its submenu beside the row (its first row lit when by keys); a click or Enter chooses: the shared `chosen` cell gets the row's id and the owner closes the menu. Escape closes one menu, ← a submenu. Accessibility: a `Menu` with `MenuItem` virtual children (disabled, has-popup).
- **Overlay ownership (kit):** `show_overlay_from(owner, …)`: a click in an owned overlay doesn't dismiss its owners as an outside click, and closing an overlay closes the ones it owns. A menu also forgets a submenu that closed itself, so → reopens it.
- **The tab menu now:** Close ⌘W, Close Other Tabs, Close All Tabs, Close Unmodified Tabs (greyed when not applicable), Close Tabs to the Left/Right (only when there are some, as IntelliJ); ─ Copy Path/Reference… ▸ (Absolute Path, Path From Project Root, File Name; IntelliJ's is a popup of its own); ─ Split Right, Split and Move Right, Split Down, Split and Move Down (and Move: the tab leaves its old group, which goes if it was its last); ─ Open In ▸ Finder; ─ Local History ▸ Show History, Revert to Revision…. Split icons are OxIDE's own (a box split by a line). Left out until they exist: Add to Agent Context, Copy Reference, Pin Tab, Open Tab in New Window, Configure Editor Tabs…, Reopen Closed Tab, Bookmarks, Override File Type, Git, Rename File…, the language's submenu, Create Gist….
- **Verified:** menu tests (keys past a disabled row and a separator; → opens a submenu lit at its first row, the keys go to it; Escape closes only it; → reopens it, Enter chooses its second row; closing the menu closes the submenu; a click on a disabled row does nothing; hovering opens the submenu beside the menu; a click in it chooses without dismissing the menu); the tab menu test (closes); snapshots of the menu on a tab and its Copy Path submenu open; fmt, clippy, all tests, the three verifiers.

### D-232 · The Find tool window as IntelliJ's; unavailable without results (user)
- **What (Chris, a screenshot of RustRover's Find window):** that layout, and the window disabled when there are no tabs.
- **Tree:** the flat list became a `TreeView`: Targets ▸ "Occurrences of 'x' in Project" (Find Usages: "Usages of 'x' in Project"; tab titles "Occurrences of 'x'" / "Usages of 'x'"; Find in Files now passes the bare query), then "Found occurrences in Project N results" (bold, the count muted) ▸ Unclassified ▸ the module (the project folder's name, module icon) ▸ each folder relative to it (`src`, `src/routes`; a file at the root directly under the module) ▸ the usages, each "line  code". The screenshot has no file level; I add one only where a folder has usages in several files, else lines from different files would mix with nothing saying which. Code is coloured by its language a line at a time (a one-line parse: cheap for thousands of results, but a line inside a block comment or a multi-line string can colour wrongly), the usage bold in the plain text colour, the colours cut around it.
- **Tree view additions:** `set_hide_root` (the root's children are the top level), `set_iconless` (no icon; the label where it would be), `set_node_spans` (labels in styles of their own); also expansions use them. A selection before the view is laid out no longer scrolls (it scrolled as if the view were 0 px tall: the results opened scrolled down).
- **Toolbar:** `IconBar::vertical()`: Previous / Next Occurrence (select and open the usage; nodes are numbered in display order), Expand All, Collapse All | Preview Source (a toggle, on). The screenshot's Rerun, settings and the eye (read/write access) aren't there yet; nor are ⌥⌘↑/↓ as keys. The preview icon is OxIDE's own.
- **Preview:** a split (the tree, then the preview, 560 px, 1 px divider) whose right pane shows the selected usage's file read-only, at the usage, selected; parsed on a worker and coloured as Find in Files' preview (`apply_preview_parse` serves both); within the same file it moves rather than reopening. "Select item to preview" when nothing's selected; Preview Source off slides the pane shut.
- **Unavailable without results:** the stripe button is hidden, ⌘3 and the menu item are disabled, and closing the last tab hides the window.
- **Verified:** tests (the tree for three usages in two folders: the rows, the file level only where needed, Targets without an icon, the usage's spans; colours cut around the usage; tabs replace, open, switch and close, then none; the window unavailable without results, available with); a snapshot of Find in Files' results for "update" in the Find window (the tree, the toolbar, the preview at the selected usage); fmt, clippy, all tests, the three verifiers.

### D-233 · Visibility marks on symbols in Structure (user)
- **What (Chris):** "add private/public indicator in the structure tab for symbols", as RustRover's (its Structure showed `router()` with a green public mark and private functions with a lock).
- **Syntax (language-neutral):** `oxide_syntax::Visibility` (Public, Restricted, Private) on each `Symbol`, `None` where it doesn't apply. A grammar opts in with `with_visibility(modifier_kind, of)`: the platform finds the symbol's child of that node kind and passes its text, the symbol's kind, and its parent symbol's kind and label to the language's `of`. (`symbol()` now builds its label with the same helper.)
- **Rust (`oxide-lang-rust`):** `visibility_modifier`; `pub` public; `pub(crate)`, `pub(super)`, `pub(in …)` restricted; none private. None for `impl` blocks, enum variants and their fields, `macro_rules!` (`#[macro_export]` decides, not a modifier), members of a trait, and methods of a trait's `impl` (a parent whose label has ` for `), all as visible as what they're in.
- **Marks:** OxIDE's own padlocks after IntelliJ's visibility icons: public open and green (`#5FB865`), restricted outlined amber (`#D6AE58`) with a dot, private closed and red (`#E55765`) (redrawn by D-234). `TreeView::set_node_marks`: a second icon just after the row's icon, the label 14 px further right. Structure and the File Structure popup show them; breadcrumbs don't.
- **Verified:** a Rust test (a public struct with a public and a private field, `pub(crate) fn`, a private fn, an inherent impl's public and private methods, a trait impl's method, a trait's method, an enum variant and its field); a snapshot of Structure on the fixture's `routes/todos.rs` (`router()` public, the handlers private); fmt, clippy, all tests, the three verifiers.

### D-234 · Visibility marks redrawn as RustRover's (user)
- **What (Chris, a close-up of RustRover's Structure):** D-233's marks were wrong. RustRover's are outlined padlocks with a tinted inside: private a red closed padlock, its shackle an arch over the middle; public a green padlock whose shackle is open and offset to the right (its left leg on the body, its right leg free). Redrawn that way (stroke in the colour, fill the same colour at 20%); restricted is an amber closed one. Still OxIDE's own drawings.
- **Verified:** a snapshot of Structure on the fixture's `routes/todos.rs`, enlarged against Chris's close-up; fmt, clippy, all tests, the three verifiers.

### D-235 · A hairline under the Find window's header; previews colour as soon as they're parsed (user)
- **Hairline (Chris):** a 1 px `theme::SHELL` line between the Find window's header and its content (toolbar, tree, preview), as the editor's gutter hairline (D-228).
- **Bug (Chris: "I go from a MD file to Rust and until I scroll the Rust does not get highlighted"):** a preview editor is drawn with interim colours, and its file's parse arrives later from a worker (D-208). `set_line_styles` forgot the rows' kept styles and `restyle` only repainted rows it had kept styles for, so after new styles it repainted nothing, and the rows on screen kept the interim colours until something else repainted them (a scroll). It showed when the preview had drawn before its parse finished. Now `set_line_styles` marks every visible row for the next `restyle`. This fixes Find in Files' preview too (same path), and any editor given new styles after drawing.
- **Verified:** an editor test (drawn, then new styles: `restyle` repaints the three lines and the empty last one, then nothing more); a snapshot of the Find window's header and its hairline; fmt, clippy, all tests, the three verifiers.

### D-236 · The Find window's divider a SHELL hairline; Rerun (user)
- **Divider (Chris):** the line between the results and the preview was `theme::BORDER`; now a `theme::SHELL` hairline, grabbed 10 px wide (4.5 px either side of the line; splits grab 6 by default). `SplitOptions` has `line` (its colour) and `grab` for this.
- **Rerun (Chris: "missing the refresh button"):** the toolbar's first button (IntelliJ's refresh icon), greyed on a tab that can't run again. Each tab remembers how (`usages::Rerun`):
  - Find Usages: the symbol's name, file and position where it was asked. Rerun opens the file there and asks the language server again (so it moves the editor to the symbol, unlike IntelliJ, whose rerun doesn't navigate; asking needs an editor's caret).
  - Find in Files: its `Search` (query, context, mask, scope; `Outcome::FindWindow` now carries it). Rerun lists the scope's files again (`find_in_files::files_for`, shared with the popup) and searches them on a worker (`rerun_search`: open editors' text over the disk's, the search context through the syntax classifier, at most 5,000 matches), then the results replace the tab.
- **Verified:** tests (`rerun_search`: two matches, an open editor's text over the disk's, a comment excluded; Rerun greyed until a tab can run again, handed over once when clicked); snapshots of the Find window with the Rerun button and the hairline, and after clicking Rerun (the same nine results, the tab replaced); fmt, clippy, all tests, the three verifiers.

### D-237 · Indent guides reach the Find window's tree (user)
- **Bug (Chris):** turning on indent guides (D-229) didn't change the Find window's tree. The setting was applied to each tool window's direct children only, and since D-232 the Find window's tree sits deeper (its column, its row, its split). Now it reaches every `TreeView` under a tool window, however deep.
- **Verified:** a workbench test (the setting on: the Find window's tree already has guides); fmt, clippy, all tests, the three verifiers.

### D-238 · The Run window is unavailable without runs (user)
- **What (Chris):** "make the run panel disappear when no active runs". As the Find window (D-232): while the Run window has no tabs (a run, finished or not, keeps its tab until it's closed, as IntelliJ's), its stripe button is hidden, ⌘4 and its menu item are disabled, and it hides if it was showing (a layout remembered with it open, the last tab closed). A run that's been asked for counts at once (`Run::has_tabs` includes the pending one), so starting one brings the window. I read "no active runs" as no run tabs; hiding the window when every run has finished would take their output away.
- **How:** one helper for both (`tool_window_available`, `sync_available`), checked each frame after each window's sync.
- **Verified:** a workbench test (hidden and disabled at first; a run asked for: shown and enabled); a startup snapshot of the left stripe without the Run (or Find) button; fmt, clippy, all tests, the three verifiers.

### D-239 · Tree rows in full and their highlight; Run and Debug empty states (user)
- **Highlight (Chris):** a selected row's rounded highlight spans the view as before, or the whole row where the row is wider (with the tree scrolled sideways, from its left edge out to the label's end), instead of being cut at the view's edge.
- **Rows in full, at once (Chris, a recording of RustRover):** the expansion (D-230) shows as soon as the mouse is over a clipped row (no 1 s wait), as a rounded box the shape of the highlight (a pixel in from the row, radius 4): on the selection's colour when the row's selected, blending into its highlight; otherwise on the panel's colour with an outline (`theme::BORDER`) only where it sticks out past the view (`Expansion::border`, clipped to there).
- **Run (Chris, revising D-238):** the Run window stays available without runs (its stripe button will be one users can choose to show), and says "Nothing to show" (muted, centred) until a run starts. D-238's hiding now applies to the Find window only.
- **Debug (Chris, a screenshot of IntelliJ's):** until a session, the Debug window shows how to start one: "To debug your code, do one of the following:", "— Click the Run icon in the editor gutter", "— Launch a run configuration (⌃⌥D)" (the link opens the Debug… chooser), and a help link "Debugging code" (to RustRover's debugging guide until OxIDE has documentation). The header's Debugger and Console tabs hide meanwhile. IntelliJ's "Select "Debug…" in the editor context menu" is left out: the editor has no context menu yet.
- **Kit:** `Link` (link-blue text, optional icon, pointing hand, click callback; accessibility role Link); an empty-state helper (an opaque layer over a tool window's body, its content centred); a help icon of OxIDE's own.
- **Verified:** tests (an expansion at once, with the highlight's box and radius, none outlined for the selection; Run available with "Nothing to show" until a run is asked for; the Debug window's empty state shown); snapshots of the Run and Debug windows empty, and of a long file name hovered unselected (outlined past the edge) and selected (the highlight carried across); fmt, clippy, all tests, the three verifiers.

### D-240 · Vertical scrollbars hide too; expansions opt-in, outlined in SHELL; rail tooltips (user)
- **Scrollbars (Chris: "auto hide the Y scrollbars too except for the editor panel"):** `Scrollbars` hide the vertical bar as they hide the horizontal one (D-192): shown while the view scrolls up or down or the mouse is near its edge, for 2 s after, or while its thumb is held (`wake_v`, `v_hides_at`; its timer is a cell, so a scroll from a `&self` path wakes it). The tree view, the kit scroll view, the terminal (on scrolling through its history, not on output arriving) and Find in Files' list wake it and repaint its column when it hides. The editor's vertical bar is its own (with the error stripe) and stays.
- **Expansions (Chris):** opt in (`TreeView::expanding`): the Project tree and the Find window's tree; not Structure. Their outline past the view's edge is `theme::SHELL`, not `BORDER`.
- **Rail tooltips (Chris, a recording of RustRover):** a tool window stripe button's tooltip is IntelliJ's larger one (`RailTooltip`): 30 px tall, 13 px text, the name then its shortcut muted, rounded 6 with a `#43454a` edge, beside the button and vertically centred on it, to its right, or to its left from the right stripe (`Placement::Side`, flipping without room). A widget asks for it with `Widget::rail_tooltip`; its tooltip text's shortcut follows two spaces. Same timing as other tooltips (0.6 s, then at once while moving between buttons).
- **Verified:** tests (the vertical bar hidden until woken; expansions only where opted in); snapshots of the Project and Structure stripe tooltips and the right stripe's (flipped left); fmt, clippy, all tests, the three verifiers.

### D-241 · Tool window header controls: a window's own, then Options and Hide (user)
- **What (Chris, a recording of RustRover):** every tool window has standard header controls, which it can turn off, and some have their own. As IntelliJ's: they show on the right of the header while the window is hovered or holds the focus (and while its Options menu is open).
- **Model:** `ToolWindow::controls: Controls { custom: Vec<ToolControl>, options, hide }` (default: no custom, both standard on). A `ToolControl` is an icon, a name (its tooltip; a shortcut after two spaces) and an action; `Expand All`/`Collapse All` act on the window's tree, others go through the workbench's actions. Built into the header as an `IconBar` after the title (and any title accessory), right-aligned.
- **Standard:** Options (⋮): a context menu (D-231) with Move To ▸ Left Top, Left Bottom, Bottom, Right (the side it's on greyed) and Hide (⇧⎋). Hide (—): hides the window. ⇧⎋ is IntelliJ's Hide Active Tool Window, new here (`toolwindow.hideActive`): it hides the window holding the focus.
- **Move To:** the window's content goes to that area and its stripe button to that side's place: the left stripe's first group, its second group (after the divider, which now always exists and hides while empty), its foot (bottom windows), or the right stripe (which shows with a button and hides without). If it was showing it shows there. Moved windows are remembered per project (`anchors` in the workspace state) and moved back on opening before the layout's shown windows are restored.
- **Hover:** `WindowDelegate::hover_changed` (new): the kit window calls it when the widget under the mouse changes, so the controls appear without a frame being due; also checked each frame (focus).
- **Per window:** Project: Select Opened File (◎, new action `project.selectOpenedFile`: the active editor's file selected in the project tree, its folders opened; `FileTree::find`), Expand All, Collapse All, then Options and Hide. Every other window: Options and Hide (their own toolbars, as the Commit and Find windows', stay in their bodies). IntelliJ's New (+) on Project isn't there yet (OxIDE can't create files from the tree).
- **Icons:** Options, Hide and Select Opened File are OxIDE's own, in IntelliJ's style.
- **Verified:** tests (the controls hidden until the window holds the focus; Options and Hide by default; moving to the right moves the content and button, shows the right stripe, keeps it showing, and is saved; the — hides it; moving back hides the right stripe; a tree node found by its path); snapshots of the Project header hovered (◎, expand, collapse, ⋮, —), its Options menu with Move To open, and Project moved to the right; fmt, clippy, all tests, the three verifiers.

### D-242 · The gutter: breakpoints in place of numbers, fades, smaller numbers, the current line through it (user)
- **Breakpoints (Chris, superseding D-168):** a breakpoint's dot replaces its line's number again (as D-167 and IntelliJ's New UI), right-aligned to where the numbers end; the 18 px breakpoint column is gone (the gutter is that much narrower). With the mouse over a number, a faint dot (55% red) grows in over 0.12 s as the number fades out, and goes the same way when the mouse moves on; a click sets the breakpoint as before.
- **Fold markers (Chris):** a block's chevron (and a doc comment's book icon) fades in and out over 0.12 s with the gutter hover instead of appearing at once; a collapsed fold's stays.
- **Numbers (Chris):** 2 px smaller than the text, vertically centred on their line, and lighter (`#a1a3ab`) on the caret's line.
- **Current line (Chris):** its highlight runs through the gutter (stopping at the gutter's hairline).
- **How:** the editor's `update` steps the fades (`step_gutter_fades`), repainting only the cells involved; a number fading is shaped with its alpha, uncached.
- **Verified:** an editor test (the gutter without a breakpoint column; the dot half shown after 0.06 s, fully after 0.12 s, gone and forgotten after the mouse moves into the text); 8 new editor-spike steps painting each frame of the hover's fades coming and going, 0 differing pixels; a snapshot of the gutter (the caret's line highlighted through it with a lighter number; the hover dot in place of 5); fmt, clippy, all tests, the three verifiers.

### D-243 · The breakpoint dot's reveal quicker; a pointing hand over numbers (user)
- **What (Chris):** the hover dot (D-242) reveals in about 0.75 of the time, and the cursor over it is a pointing hand. The dot now fades over 0.09 s (`DOT_FADE`, three quarters of the fold markers' 0.12 s, which stay as they were); the cursor is a pointing hand over any line's number (not below the last line), as over a gutter icon.
- **Verified:** the editor test (half shown after 0.045 s; the constant 0.09 s); fmt, clippy, all tests, the three verifiers.

### D-244 · Context menus in the project tree and the editor, with file operations (user)
- **What (Chris agreed to the recommendation):** IntelliJ's context menus for the project tree and the editor, and the file operations they need: new files and folders, rename, delete.
- **Project tree:** a right-click selects the row and opens its menu (`TreeView::on_menu`, with the row's file and where). Rows: New ▸ File, Directory (in the row's folder, or beside a file); Copy Path/Reference… ▸ Absolute Path, Path From Project Root, File Name; Rename… (⇧F6) and Delete… (⌫), not for the project's own folder; Open In ▸ Finder, Terminal (a new terminal session started in that folder, `TerminalPanel::request_new_in`). With the tree focused, ⇧F6 and ⌫ rename and delete its selected file (⌫ still edits speed search's text while it's open). The Project header has IntelliJ's New (+, `project.new`) before Select Opened File: File or Directory in the selected folder.
- **Editor:** a right-click moves the caret there, unless it's inside the selection (which the menu then acts on), and opens IntelliJ's editor menu with what OxIDE has: Show Context Actions (⌥⏎); Cut, Copy, Paste; Find Usages (⌥F7); Refactor ▸ Rename…; Folding ▸ Expand, Collapse, Expand All, Collapse All; Go To ▸ Declaration or Usages, Implementation(s), Type Declaration; Run and Debug the item at the caret (when it's runnable; Debug only for a kind a debugger runs, as the gutter's menu); Reformat Code; Copy Path/Reference… ▸; Open In ▸; Local History ▸; Git ▸ Annotate with Git Blame. Rows are greyed by the same validation as the main menu. The editor only reports the click (`EditorView::take_context_menu`); the workbench builds the menu, so `oxide-editor` names no action it doesn't own.
- **Operations:** the name is asked in the status bar's prompt (`GoToLine::show_titled_with`, pre-filled for Rename). New File makes any folders on the way (`src/new.rs`), refuses an existing name and opens the file; New Directory makes the path. Rename refuses an existing name, closes the affected tabs (saving them), renames, and opens them at their new paths (at the old ones if it failed). Delete asks first (a `Dialog`: Delete / Cancel), closes affected tabs, and moves the file or folder to the Trash (`oxide_ui::move_to_trash`; macOS's `NSFileManager trashItemAtURL`). Elsewhere it reports that it can't and **deletes nothing**: never an outright delete. The file watcher refreshes the tree.
- **Debug's empty state** (D-239) gets back its line `— Select "Debug" in the editor context menu`, now that there is one.
- **Not done:** Cut/Copy/Paste of files in the tree; telling the language server about renames (`workspace/willRenameFiles`, so `mod` paths would follow); the Trash on Windows and Linux; a renamed file's undo history (its tab closes and reopens); Rename's prompt selecting the stem only, as IntelliJ's.
- **Found by the tests:** renaming a single open file reopened it at `new-name/` (a joined empty path) and failed; fixed.
- **Verified:** tests (a tree row's right-click selects it and asks for its menu with its path; the editor's right-click moves the caret, but not inside a selection, and asks once; the project menu has no Rename/Delete for the root and has them for a file; New File with a folder on the way, opened; New Directory; Rename with the tab following; the editor menu's actions); snapshots in a copy of `axum-service` (the project menu on `Cargo.toml`; the editor menu with Run/Debug; Rename File's prompt filled in); fmt, clippy, all tests, the three verifiers.

### D-245 · Rounded selections, as RustRover's (user)
- **What (Chris, a screenshot of RustRover):** the editor's selection is one shape with rounded corners rather than square rows: each line's part keeps its extent (to the line's end, plus a character for a selected newline, as before), and a corner is rounded (`SELECTION_RADIUS`, 3 px, measured from the screenshot) where the outline turns outwards, where the row above or below doesn't cover it. Inward corners stay square, as RustRover's appear to.
- **How:** before drawing, the editor works out every selection's extent on each row in view and on the rows just above and below it (`selection_spans`, using the same cached shaping and wrapped-row placement as drawing), so a row's corners come out the same whether it's drawn fresh or blitted by a scroll. `selection_corners` decides each row's four corners from its neighbours' extents (to half a pixel). A row whose corners are all alike is one quad; one with mixed corners is four quarter quads, each the whole row's rounded or plain quad clipped to its quarter, the quarters split on device pixels so they meet exactly. No new primitive.
- **Damage:** unchanged. A row's corners depend only on rows of the same selection, and a selection change already repaints all of its lines before and after.
- **Verified:** a test of the corners (alone; a mid-line first row over a full one; equal starts; a row ending where the next starts; ends equal to half a pixel); 6 new editor-spike steps (⇧← and ⇧→ one character, ⇧↓ and ⇧↑ one row, scrolling one row down and back with a 4-line selection in view; 0 differing pixels, blits included); a snapshot of a selection from mid-line over full lines and empty ones in a copy of `axum-service`; fmt, clippy, all tests, the three verifiers.

### D-246 · Selections' inward corners rounded too (user, superseding part of D-245)
- **What (Chris, a screenshot of a short `);` line between longer ones):** D-245 left inward corners square; they're rounded as well, so the selection's outline has no right angles. Where the row above or below runs on past a row's end (or starts before its start), the corner between them gets a fillet of the same 3 px radius, narrower if the neighbour runs on less than that.
- **How:** no new primitive. A fillet is the square just outside the corner minus a quarter disc: drawn as a quad shaped as a circle of twice the radius, centred on the fillet's arc, with a transparent fill and a border as wide as the radius (so the border's inner edge is the arc), clipped to that square (`selection_fillets`). The quad shader clips on pixel centres, so the selection rows' left and right edges are now rounded to device pixels, and the fillets meet them with no seam; the selection colours are opaque.
- **Verified:** a test of the fillets (a short row between longer ones: one above and one below its end; a row starting right of the one above: one before its start, and one narrowed where the neighbour runs on only 2 px; none when flush or not touching); the D-245 editor-spike steps, 0 differing pixels; a snapshot with empty-line stubs between longer lines; fmt, clippy, all tests, the three verifiers.

### D-247 · The editor's selection is grey without the focus (user)
- **What (Chris, a screenshot of RustRover with its window in the background):** when the window isn't focused, the editor's selection is RustRover's grey, `#4c4f56` (sampled from the screenshot's selected rows; its editor background is `#191a1c`), not the dark blue `SELECTION_INACTIVE` (`#0d293e`) the editor shared with lists and fields.
- **Also while the editor itself isn't focused** (another widget in a focused window): the editor already used one inactive colour for both cases, and the screenshot doesn't tell them apart (its focus may be in the terminal), so both are grey. Easy to split if Chris wants blue there.
- **How:** `theme::EDITOR_SELECTION_INACTIVE`, used only by the editor; lists, text and search fields keep `SELECTION_INACTIVE`. Repainting is unchanged: a window focus change already repaints the focused widget, and losing the widget focus repaints the selection's lines.
- **Verified:** a snapshot with the focus moved to the project tree after selecting (grey, rounded as D-245/D-246); fmt, clippy, all tests, the three verifiers.

### D-248 · Moving files: tabs follow in place, the language server updates references, Cut/Copy/Paste and drag and drop (user)
- **What (Chris agreed to all three follow-ups to D-244):** Rename keeps a file's tab (and selects only the name in its prompt); renames and moves tell the language servers first, so rust-analyzer updates the `mod` line and `crate::` paths; the project tree gets Cut, Copy and Paste of files and drag and drop.
- **One move for all:** Rename, Paste after Cut and a drop go through `start_move`: refuse moving into itself or over an existing file; save the files' open documents; ask every running server that registered `workspace.fileOperations.willRename` (the client now offers `fileOperations.willRename`/`didRename`) for `workspace/willRenameFiles`; when all have answered, or after `MOVE_WAIT` (1.5 s; a timer wakes it, the UI never waits), apply their edits with the existing `workspace_edit::apply`, move the files, send `workspace/didRenameFiles`, and save the files the edits changed. One move at a time.
- **Tabs follow in place:** an open file keeps its editor (text, caret, undo, scroll) and its path changes (`EditorArea::retarget`, the editor's own `path` too, tab titles redone), with which view is a document's primary, remembered folds and breakpoints (sent again to a running debug session). The analysis treats an editor whose path's URI changed as closed and opened (`didClose` old, `didOpen` new). If the extension changes, the file is reopened instead, as its language (grammar, server) may change.
- **Found live, fixed:** renaming `models.rs` to `entities.rs` in a copy of `axum-service`: rust-analyzer's edits arrived (`mod entities;` in `main.rs`, `use crate::entities::…` in `state.rs` and `routes/todos.rs`), but `main.rs` then showed "file not found for module `models`". That was `cargo check` (rust-analyzer's check on save) reading the disk, where `main.rs`'s edit wasn't saved yet. Fixed by saving the files a move's edits change right after it. The servers are also sent `workspace/didChangeWatchedFiles` (the moved files created and deleted), so a server that watches files itself has them before the edits naming them arrive. After that: no problems, and `cargo check` builds.
- **Rename's prompt** selects the name without its extension (`TextField::select`; all of `.gitignore`, `Makefile` or a folder's name), as IntelliJ's.
- **Cut, Copy, Paste:** in the tree's menu (Cut ⌘X, Copy ⌘C, Copy Path/Reference…, Paste ⌘V, as IntelliJ orders them; not Cut or Copy for the project folder; Paste greyed with nothing cut or copied) and as ⌘X, ⌘C, ⌘V while the tree has the focus (speed search's field takes them first while it's open). Paste goes into the selected folder, or the selected file's. A cut file moves; a copied one is copied (a folder whole), and where its name is taken the prompt offers a free one (`c_copy.txt`, then `c_copy2.txt`). The path goes on the system clipboard too, as IntelliJ's; not from tests, which would overwrite the real clipboard (`path_to_clipboard`).
- **Drag and drop:** `TreeView::on_drop` (opt-in; the Project tree): a row pressed and moved 4 px drags; the folder under the mouse (a file's own folder) is outlined in IntelliJ's accent `#3574f0` over a faint fill, in the selection's shape, repainting just that row as it changes; dropping moves the file there. Not the root, not into itself, not where it already is. No dragged image, no scrolling at the edges, no confirmation (IntelliJ shows its Move dialog); a move can be moved back.
- **Not done:** Local History doesn't follow a moved file (its log is by path); several files at once (the tree selects one row); moves across volumes; a server that asks only for some files (`fileOperations` filters) is asked about all.
- **Verified:** tests (Rename keeps the same editor, its unsaved edit saved first and moved, undo and a breakpoint moved; a new extension reopens; a drop into a folder, then the folder renamed, the tab following; not into itself; Cut then Paste; Copy then Paste, the taken name asked with a free one offered, a folder copied whole, not into itself; name stems; a tree row dragged: not for a 2 px move, onto a folder, onto a file meaning its folder, not into itself or where it is); live in a copy of `axum-service` with rust-analyzer (above); 4 new ui-spike verifier steps (press and move 2 px, over one folder, over another, dropped), 0 differing pixels, and a saved frame of the outline (ui-spike now saves frames with `OXIDE_VERIFY_PNG_DIR` too); fmt, clippy, all tests, the three verifiers.

### D-249 · The stripes' buttons dim while the window is in the background (user)
- **What (Chris, a recording of RustRover):** when the window isn't focused, the tool window stripes' icons dim, left and right, coloured icons too, and the selected button's highlight with them (Chris corrected a first version that kept the highlight). In the recording they change at once (no fade) as the window gains and loses focus.
- **Measured:** over the stripe's background, unfocused icons show 0.52–0.60 (mean 0.54) of their focused contrast across 154 stroke pixels; the selected button's highlight goes from 62 to 48 over a background of 31, the same 0.55. OxIDE draws icons and highlight at 0.55 opacity (`stripe::INACTIVE_OPACITY`), a label-only button's text likewise.
- **How:** `StripeButton::draw` reads `DrawCx::is_window_focused`. The window repaints only the focused widget on a focus change, so the workbench's `window_focus_changed` repaints both stripes (two narrow columns, once per focus change).
- **Also:** `WidgetTree::set_window_focused` (the host uses it; tests too), and snapshot inputs `blur` and `focus` (the window to the background and back), so focus-dependent drawing can be checked headless.
- **Verified:** a test (both ways, the left stripe is repainted); snapshots focused and after `blur` (the icons and the Project button's highlight dimmed on both stripes); fmt, clippy, all tests, the three verifiers.

### D-250 · Find in Files' preview coloured again (user)
- **Bug (Chris: "ensure syntax highlighting once again works in find in files dialog"):** the preview showed plain text. Its parse (D-208) was applied by looking the preview editor up in the IDE's widget tree, but since Find in Files moved into a window of its own (ADR 0013, D-197) the editor lives in that window's tree, so it was never found and the parse was dropped. When D-232 made `apply_preview_parse` serve the Find tool window's preview too it kept the same lookup, which is right for that one (it is in the IDE's tree).
- **Fix:** `FindInFiles::window()`; the parse for Find in Files' preview is applied in its window's tree, the Find window's in the IDE's.
- **Not done:** the result rows themselves aren't coloured (IntelliJ colours them; OxIDE's never were, only the preview). The Find window's tree colours its rows a line at a time (D-232); the popup's list could do the same.
- **Verified:** a snapshot of Find in Files for `AppState` in a copy of `axum-service` (before: the preview plain; after: coloured as the editor). No test: the popup needs a window and a waker, which the workbench's tests don't have (an honest gap).

### D-251 · Editing essentials: comments, moving lines and statements, Join Lines, Toggle Case, Extend Selection, Recent Files, bookmarks, several files in the project tree, Local History through moves (user)
- **What (Chris: "Do the entire lot"):** IntelliJ's everyday editing commands OxIDE lacked, with its macOS keys, plus the follow-ups to D-248.
- **Comments (⌘/, ⌥⌘/):** a language contributes its comment syntax (`CommentContribution`: extensions, line token, block tokens; Rust `//` and `/* */`, Markdown `<!-- -->`), set on its editors as they open (`EditorView::set_comment_tokens`). ⌘/ comments the selection's lines (or the caret's) at their least indent with a space after the token, or uncomments them if every non-blank one is commented; without a selection the caret moves down a line, as IntelliJ's. A language without line comments gets its block comments around the line's text. ⌥⌘/ wraps the selection in block comments or unwraps it; without a selection it inserts both with the caret between. One undo step each.
- **Move Line Up/Down (⇧⌥↑/↓):** the selection's lines (or the caret's) swap with the next, carets with them; not past the first line or the final newline.
- **Move Statement Up/Down (⇧⌘↑/↓):** from the syntax tree (`oxide_syntax::statement_swap`): the statement on the caret's line is the smallest node around it that has lines of its own among siblings (so from any line of a multi-line statement it's the whole statement), taking with it the comments and attributes directly above (`is_extra`, or a node kind naming an attribute, decorator or annotation: tree-sitter conventions, no language named); it swaps with its sibling before or after (with that one's attached lines), the lines between staying. At a block's first or last statement nothing happens (IntelliJ moves it out of the block; not done). Without a syntax tree it moves the line. ⇧⌘↑/↓ were Move Caret to Text Start/End with Selection, which IntelliJ's macOS keymap has on ⇧⌘Home/End, so those moved there.
- **Join Lines (⌃⇧J):** the selection's lines, or the caret's with the next: indent and line ending become one space (none after `(` or `[` or before `)`, `]`, `.`, `,`, `;`), a following line comment's token goes when the line before is a comment too, the caret at the join.
- **Toggle Case (⇧⌘U):** the selection, or the word at the caret: upper case unless it has no lower case, then lower.
- **Extend/Shrink Selection (⌥↑/⌥↓):** the word first, then each node around the selection from the syntax tree, with a bracketed or quoted node's contents before the node (`oxide_syntax::selection_ranges`), then the line and the whole text. Shrink goes back the way Extend came while the selection is still the one it made. Example: from inside `AppState` in `let state = AppState::new();`: `AppState`, `AppState::new`, `AppState::new()`, the statement…
- **How the editor and the workbench split them:** the editor does the text commands (comments, lines, case) itself. Extend/Shrink and Move Statement need the syntax tree, which the workbench has: it works out the result, hands it to the editor (`prepare_selection`, `prepare_swap`) and sends the action again, so the edit goes through the editor's own action path (change snapshot, damage, undo) rather than editing the buffer from outside.
- **Bookmarks (F3, ⌘F3):** F3 toggles one on the caret's line, shown as a blue ribbon in the gutter's icon column (`bookmark.svg`, OxIDE's own); they move with edits as breakpoints do, and with lines moved by Move Line and Move Statement (breakpoints too). ⌘F3 (Show All Bookmarks) lists them in a popup (file:line and the code), Enter goes there. Remembered per project. F3 and ⇧F3 were also Find Next/Previous (IntelliJ's Windows keys); on macOS those are ⌘G and ⇧⌘G only, so F3 is the bookmark's. Not done: a bookmark on a line with a run marker isn't drawn (the marker has the column; it's still listed); mnemonic bookmarks (⌥F3); a Bookmarks tool window.
- **Recent Files (⌘E):** a popup of the files shown lately, most recent first (then any other open tabs), the previous one selected, so ⌘E Enter goes back; type to search, as File Structure's. Remembered per project, follows moved files. IntelliJ's also lists tool windows on its left; not done.
- **The popup:** `list_popup::ListPopup`, a titled `TreeView` of rows (icon, name, muted detail) with speed search, as File Structure's (D-218).
- **Several files in the project tree:** `TreeView::multi_select` (opt-in, the Project tree): ⌘-click adds or removes a row, ⇧-click and ⇧↑/⇧↓ select a range from the last clicked row, a plain click on a selected row keeps the others until release (so they can be dragged together) and then leaves it alone. `selected_paths` leaves out rows inside a selected folder. Delete (one confirmation: "Move these N items to the Trash?"), Cut, Copy (the paths on the clipboard, one a line), Paste and drops take them all; Rename is greyed with several. Pasting several copies gives a taken name a free one without asking (one still asks). The other selected rows join the change snapshot, so only the rows that join or leave repaint.
- **Local History follows moves (D-248's gap):** `History::moved` copies a moved file's revisions (each file inside a moved folder too) to its new path, in the log as well; the old path's stay.
- **Found by the verifiers:** with a bookmark set, inserting a line above it moved the mark but repainted nothing in the gutter (the text's rows are blitted, the gutter's numbers stay put), leaving the old ribbon on screen (28 later steps differed). The same was true of breakpoints, unseen because no verifier step had one set while lines were inserted. Now each moved mark's gutter cell repaints where it was and where it is.
- **Verified:** tests (buffer: moving lines up and down with the caret, not past the ends, one undo step; swapping line blocks around a gap; joining with one space, tight around brackets, a comment's token dropped; toggling case on a selection and a word; line comments at the least indent and back, the caret moving down; block comments on, off, and empty; syntax: Extend's steps through `alpha`, `alpha, beta`, `(alpha, beta)`, the call…; a statement swapping with a multi-line one from any of its lines, a function with its doc comment and attribute, nothing for a block's first statement or a blank line; editor: ⌘/ with line and with block tokens, prepared selection and swap, bookmarks moving with an inserted line, with Move Line and with a swap; workbench (no grammar there): Extend word → line → all and Shrink back, Move Statement falling back to the line, ⌘/ with a contributed token, a bookmark moved by an edit and listed, Recent Files with the previous file selected and Enter opening it, several files cut and pasted and copied and pasted; tree: ⌘-click, ⇧-click, ⇧↑, a folder's selected child left out, two rows dragged together, a plain click leaving one; Local History after a folder move; the workspace state round trip with recent files and bookmarks); snapshots in a copy of `axum-service` (Extend Selection three steps from `AppState`; Move Statement down past the three-line `let app`; ⌘/ and the caret moving down; the bookmark ribbon; Show All Bookmarks; Recent Files with the previous file selected); 7 new editor-spike steps and 4 new ui-spike steps (each a row or a line), 0 differing pixels; fmt, clippy, all tests, the three verifiers.

### D-252 · A Build tool window; the Cargo sync reports there (user)
- **What (Chris: "move the cargo fetch into the build tool window like in RustRover, and I guess also build the build panel. It will also be a bottom aligned panel by default"):** OxIDE's Cargo sync showed only as a status bar message ("Cargo: 1 package synced (18 ms)") and the package list in the Cargo window. RustRover shows its sync in the Build tool window's Sync tab. I read "the cargo fetch" as the Cargo sync (OxIDE runs `cargo metadata --no-deps`, which fetches nothing; RustRover's sync also fetches dependencies).
- **The window (platform, `build.rs`):** Build, at the bottom (a hammer on the stripe, OxIDE's own icon in IntelliJ's style; no default key, as IntelliJ's macOS keymap). A tab per kind of run, in the title (as Run's); each shows its last run: a tree of a headline (`Sync axum-service: finished at 00:50` with the total time, or `failed at …: why`) and its steps (a status icon from the test runner's: passed, error, not run yet for running; each step's time muted after it), a hairline, and the tools' output in a read-only console (the Run window's `ConsoleDoc`: commands italic grey, standard error red). Long rows show in full on hover. "Nothing to show" before any run.
- **How profiles report (`profile::BuildEvent`):** `Started { view, title }` (replacing that view's last run), `Step`, `StepDone { ok, ms }`, `Output { text, kind }`, `Finished { ok, message }`, handed over from a background task's new `build_events()` (polled with `poll`). Generic: nothing in the workbench names a tool. A run that fails shows the window, as IntelliJ does; one that succeeds doesn't.
- **The Cargo sync:** two steps, as RustRover's first ones: Getting toolchain version (`cargo --version`) and Updating workspace info (`cargo metadata --format-version 1 --no-deps`), each its command line, its standard error, and its time; then the package count. The status bar no longer gets a message (the background task indicator still shows the sync while it runs); the Cargo window still lists packages and targets.
- **Not done:** a Build Output tab (Build ▸ Build Project, ⌘F9, `cargo build` with its errors as a tree, IntelliJ's other view); RustRover's later sync steps (the standard library, proc macros, fetching dependencies with `cargo metadata` without `--no-deps`); selecting a step to see just its output; a rerun button and Stop in the window's toolbar.
- **Verified:** a test (a run's headline while running then finished, each step with its time, the output, a failed run replacing it and saying why, the durations' format); snapshots in a copy of `axum-service` (the Build window after the startup sync: two steps with ticks and times, `cargo 1.98.0` in the output; with a broken `Cargo.toml` the window opens by itself, the second step failed and Cargo's error in red); fmt, clippy, all tests, the three verifiers.

### D-253 · The Build window: times on the right, the console's controls, a resizable divider (user)
- **What (Chris: "missing some log controls in a vertical icon strip at the far right, and the items should show datetime and duration on far right"; "the divide between logs and items should be resizable"):** three changes to D-252's window.
- **Times on the right:** each row ends with two right-aligned, muted columns: when it ended (while running, when it started) as `24/11/2026 01:01:11`, and how long it took. The headline is now just "Sync axum-service: finished" (or "running…", or "failed: why"). The tree gained `TreeView::set_node_details` (columns of text at a row's right end, each column as wide as its widest text, measured once per set; labels clipped short of them). `oxide_git::date_of` gives the date in the local zone.
- **The console's controls:** a vertical icon strip at the output's right edge (after a hairline), IntelliJ's console's: Soft-Wrap (a toggle, shown pressed when on), Scroll to End, then Clear All (empties the output; the steps stay). Print isn't there. Soft-Wrap's icon is OxIDE's own (`softWrap.svg`).
- **The divider:** the tree and the output are a `split` (the tree's pane 460 px, at least 160), a `SHELL` hairline grabbed 10 px wide, as the Find window's (D-236).
- **Verified:** the Build window's test (rows' names and details: no time while a step runs, `20 ms` once done, a 19-character date and time); snapshots (the columns aligned on the right of three rows; the strip; Soft-Wrap pressed after a click; Clear All emptying the output). Dragging the divider isn't checked here: snapshot inputs can't drag (the split itself is the Find window's, used and tested since D-236); fmt, clippy, all tests, the three verifiers.

### D-254 · The Build window's run controls on the left: Rerun, Stop, Expand All, Collapse All (user)
- **What (Chris: "we are missing replay, stop, etc from left side too"):** IntelliJ's build view has its run's controls in a vertical strip down its left. OxIDE's now has Rerun and Stop, then Expand All and Collapse All (the tree's), after a hairline before the tree.
- **How:** a run says what reruns and stops it: `BuildEvent::Started` carries `rerun` and `stop`, the profile's own actions; the window hands a click to the workbench (`Build::take_actions`), which performs it as any action, so the task's `perform` gets it. Rerun is enabled while the run isn't running, Stop while it is (only if the run has them).
- **The Cargo sync:** reruns with Sync Cargo Project (`cargo.sync`) and stops with a new `cargo.syncStop`. Its commands now run through `run_cancellable`: both pipes read on threads (a full pipe would stall the command), the child polled every 10 ms and killed once the sync's cancel flag is set; the run ends "failed: stopped". A new sync stops one still under way (one at a time).
- **Not done:** Stop isn't in IntelliJ's place for a finished run's other actions (filters, Show Warnings, the pin); there's no keyboard shortcut for Rerun or Stop in the window.
- **Verified:** tests (a stopped command killed well before it would end, one left alone ends with its output; the window handing the run's Rerun and Stop actions over, once); a snapshot (Rerun enabled and Stop greyed after the sync, Expand All and Collapse All); clicking Rerun in a snapshot performed the sync again (a temporary print, removed). Stop wasn't clicked live: the fixture's sync takes about 50 ms; fmt, clippy, all tests, the three verifiers.

### D-255 · The Build window's tabs close (user)
- **What (Chris: "we are missing the close button on the tab"):** its title tabs were made without a close handler, so the tab bar drew none (the Run window's have one). Now each has its ×: closing a tab drops that run and its view; the next sync makes it again. With none left, the window says "Nothing to show…", now centred (it sat in the top-left corner).
- **Verified:** the Build window's test (a closed tab's run gone, the empty state shown); snapshots (the × on the Sync tab; after clicking it, the centred empty state); fmt, clippy, all tests, the three verifiers.

### D-256 · A log's scrollbar shows only when there's something to scroll (user)
- **What (Chris: "the build log now shows the scrollbar even though the content does not exceed the viewport"):** the output panes are read-only editors, and the editor always draws its scrollbar's thumb (D-240 kept the editor's bar). A view that doesn't scroll past its end (`no_scroll_past_end`: the Build and Run windows' consoles, D-182) now draws no thumb while all of it fits; it appears once the output outgrows the view (the console's update repaints the whole view). Editors are unchanged: they always scroll past their last line, so their thumb always has somewhere to go.
- **Verified:** a snapshot of the Build window after a sync (four lines of output, no thumb). Not snapshotted: the thumb coming back when output overflows (the fixture's sync is too short to overflow the pane); fmt, clippy, all tests, the three verifiers.

### D-257 · The Git branch in the title bar (user)
- **What (Chris: "Add the branch selector dropdown at left hand side of title rail"):** IntelliJ's New UI widget: at the title bar's left, past the window's own controls (`oxide_ui::title_bar_leading_inset`: macOS's traffic lights, 78 px; 8 elsewhere), the current branch (a branch icon, OxIDE's own; its name; a chevron), the run widget's chooser's size and hover. A click opens the branches popup (D-156) under it. Hidden outside a repository; "detached" without a branch.
- **Kept:** the status bar's "Git: branch" button. RustRover's New UI has only the title bar's; whether to drop the status bar's is Chris's call.
- **Verified:** snapshots in a temporary Git repository (the widget showing `main`; a click opening the popup under it with New Branch…, `feature/agents` and `main (current)`); fmt, clippy, all tests, the three verifiers.

### D-258 · The Build window's steps padded above and below (user)
- **What (Chris: "add vertical padding to the item list in build pane to match the horizontal padding"):** a selected row's highlight sat 4 px in from the tree's sides but 1 px under the hairline above. The tree's rows are now inset 3 px at the top and bottom (`set_inset_top`/`set_inset_bottom`), so with the highlight's own 1 px it's 4 px all round.
- **Verified:** a snapshot (the selected headline's highlight 4 px below the hairline, as from the toolbar's hairline beside it); fmt, clippy, all tests, the three verifiers.

### D-259 · Coding agents over ACP: the client (user, ADR 0014)
- **What (Chris):** an AI agent experience (an Agents panel on the right, sessions that persist across launches outside the project, a chat tab in the editor area like JetBrains Air's; Claude Code first). Chris chose, from the recommended options: ACP through Claude Code's adapter; a mode picker with inline approvals; edits applied with a reviewable diff; sessions per project in OxIDE's data folder. Recorded in ADR 0014 with what JetBrains Air does and what the adapter reported live.
- **This step, the client (`oxide-acp`, a platform crate):** JSON-RPC 2.0 over the agent's stdio, one message a line (ACP's framing, unlike LSP's headers); a writer thread, a reader thread decoding into `AcpEvent`s (initialized, a session made or loaded, each `session/update` kind, a prompt's end, failures, the agent's permission and file requests, its exit with the end of its standard error); requests for `session/new`, `session/load`, `session/prompt`, `session/cancel`, `session/set_mode`, `session/set_config_option`, and answers to the agent's requests. It offers reading and writing files, not terminals. Unknown updates are kept by name.
- **The kit:** `DocPopup::embedded` shows Markdown in place (a chat message): no frame or padding, the width it's given, its whole height, its holder scrolling it; `set_markdown` replaces the text as it streams.
- **The boundary:** `oxide-acp` is a platform crate and "claude" is forbidden in platform crates; the agent comes as a contribution.
- **Verified:** tests (the adapter's real `initialize` and `session/new` answers, trimmed: name, `loadSession`, modes, grouped model choices, an answer dropped once taken; every update kind used: message chunks, a tool call with a diff and locations, its update keeping unsent fields, the plan, mode, title, an unknown one; the agent's permission request with its options and string id, a file read with line and limit, an error answer; the line slicing; and the transport end to end with a stand-in agent written in shell: its answer, its update, its exit with its standard error); fmt, clippy, all tests.

### D-260 · The Agents window, Claude Code, and the chat tab (user, ADR 0014)
- **What:** the second step of ADR 0014: agents as contributions, an Agents window, sessions remembered per project, and the chat tab, all live against Claude Code.
- **Contributions:** `agents::AgentContribution` (an id, a name, an icon, how to start it or why it can't). `oxide-agent-claude` contributes Claude Code, starting `@agentclientprotocol/claude-agent-acp` (an installed `claude-agent-acp`, else `npx -y`). It looks in `PATH`, Homebrew's and nvm's folders (an app opened from the Finder lacks the shell's `PATH`) and puts the folder found first on the adapter's `PATH`. Its icon is a generic orange sparkle, not Anthropic's logo.
- **The Agents window** (right; OxIDE's own icon; + for New Agent Session, also an action): each agent with its state (Ready, Starting…, Running, or why it can't start) and New Session; then the project's sessions, newest first, each with its agent's icon, its title and how long ago (a `TreeView`, Enter or a double-click reopens). Without an agent its button hides, and the right stripe hides when all its buttons do (it counted hidden buttons before).
- **Sessions:** `agents.json` in the project's state folder (never the project), keeping the agent's id for the session, its agent, its title and times; only when the workbench keeps state. The title is the first prompt's first line, then whatever title the agent gives it (`session_info_update`). A reopened session is loaded from the agent (`session/load`): its history replays into the tab. The agent replays before it answers, so a loading chat claims updates for its remembered id. One agent process per agent, started when a chat first needs it.
- **The chat tab** (an editor-area tab titled "Claude Code: title"):
  - **The transcript** (a scroll view that keeps to its end while you're there, `ScrollView::follows_end`): your messages on a tinted card; the agent's as Markdown streaming in (`DocPopup::embedded`), its thinking in italics; each tool call a card with its status icon, title and kind, its output (12 lines, as code), and its diffs, compact (the file, +/− counts, up to 14 changed lines, red and green) with Review and Undo once done; a permission request a card with the agent's own options as buttons ("Yes", "Yes, allow all edits during this session", "No"), then "Answered: …"; the plan with each step's status; stops and failures as a line.
  - **The composer:** a plain editor where Enter sends and ⇧Enter starts a line (`EditorView::submit_on_enter`, no current-line highlight there), the agent's modes and models as pickers (its `modes` and `model` setting), the status (Starting…, Working…), and Send, which is Stop while a turn runs (`session/cancel`). Prompts typed before the session is ready wait for it.
- **Files:** the agent's reads come from an open editor's text, else the disk, and its writes go through OxIDE (Local History keeps what was there; the disk; every editor showing it takes the text as one undoable edit). Only inside the project. **Found live:** Claude Code's adapter writes files itself rather than through the client's `fs/write_text_file`, so Review and Undo use the diff the agent reports (its old text): Review opens OxIDE's diff of that against the file now, and Undo writes it back (Local History keeping the current text) or, for a file the agent made, moves it to the Trash.
- **The kit:** `Widget::content_laid_out` (layout tells a widget its size and its first child's before reading its content offset), used by `ScrollView::follows_end`; scroll views now also clamp their offset when content shrinks.
- **Verified live in a copy of `axum-service`, with Chris's Claude Max sign-in (a few short prompts):**
  - a session started with Auto and Opus 5.5 from the agent;
  - "Reply with just the word OK." answered OK, saved and listed;
  - a file created by a shell command (the tool card with its output; the tab titled by the agent);
  - the session reopened with its history replayed;
  - in Manual mode, a write waited on a permission card with the agent's three options; Yes made the file, the card turned completed with Review and Undo; Undo removed it.
- **Verified by tests:** sessions' JSON and titles; the agent's write going through Local History and an open editor; a chat following its end, staying put when scrolled up, following again at the end; the adapter found (or `npx`, or why not); the boundary test (no "claude" in platform crates); fmt, clippy, all tests, the three verifiers.
- **Not done:** prompts queued while the agent works (Air's queue; Send waits); attaching files or selections to a prompt; the context and token use shown; slash commands; Review of several files at once (Air's Review Code); the plan as a live checklist widget; images; deleting or renaming sessions in the list; agents other than Claude Code (any ACP agent needs only a contribution).

### D-261 · Agents: the queue, attachments, usage, slash commands, changes, session menu, more agents (user, ADR 0014)
- **What (Chris: "do all of the 'not done yet'"):** D-260's list, except the plan as a live checklist widget and images (below).
- **Queue (Air's):** Enter or Send while the session starts or the agent works queues the prompt. It shows above the composer ("Queued" and its first line, with ✕) and goes when the session is free, one turn at a time. Its card appears in the transcript when it's sent, not when it's typed. Stop stays on the button while a turn runs.
- **Attachments:** Add… under the field lists each open file's selection ("Selection: main.rs:3-9") and the open files. The editor's menu has **Add to Agent Chat**, which puts the selection (else the file) on the last chat's prompt, opening a session if none is open. They show as chips (✕ removes). They're sent with the prompt as ACP content blocks: a file as a `resource_link`; a selection as an embedded `resource` (its uri ending `#L3-L9`) when the agent says `embeddedContext`, else quoted in a text block. The user's card lists them.
- **Usage and commands:** `usage_update` shows "N% of context" by Send; `available_commands_update` gives the slash commands, offered under the field while you type `/name` (a click completes it).
- **Changes (Air's Review Code):** each finished tool call's diffs (and writes through OxIDE) become the session's changes: "N files changed +a −r", Review Changes (a diff tab per file; Air shows one review) and Undo All. **Found live:** Claude Code's Edit reports only the strings it swapped, so D-260's Undo, which wrote the diff's old text back as the whole file, would have replaced the file with that fragment (only whole-file edits had been tried). Undo and Review now go through `agents::revert`: edits undone last first; a whole-file edit gives back what it replaced; a partial one is swapped back only where its new text is found exactly once; otherwise it says the file changed since and does nothing. Edits made by shell commands (`sed`) report no diff and aren't among the changes.
- **Sessions' menu:** a right-click in the list offers Rename… (the name prompt) and Delete… (confirmed; the record goes, its open tab closes, and the agent is asked to `session/delete` it if it says it can). Both are saved.
- **More agents and their settings:** the program search moved to `agents` (`program_dirs`, `find_program_in`, `command_at`, `installed_or_npx`) and uses `join_paths` (not `:`). New contributions: `oxide-agent-codex` (`codex-acp`, else `npx -y @zed-industries/codex-acp`), `oxide-agent-gemini` (`gemini --acp`, else `npx -y @google/gemini-cli --acp`), `oxide-agent-opencode` (an installed `opencode acp` only). Their icons are generic shapes, not the vendors' logos. The workbench adds a **custom agent**, whose name and command are settings; the command is split into words, with quotes grouping. **Settings ▸ Tools ▸ AI Agents** has an "Enable …" switch for each agent (`agents.<id>.enabled`). Claude Code is on by default and the others are off. The panel and New Session show only agents that are on, and the window hides when none is. Configure Agents… opens Settings at that page (`SettingsDialog::select_page`). Changing the custom command restarts that agent on its next prompt. The boundary test forbids "codex", "gemini" and "opencode" in platform crates too.
- **Fixed on the way:** a session title with "/" became folders in its tab's name and breadcrumbs ("Claude Code: Src › main.rs first lines"); tabs now use "∕". Tool output's tabs and "→" after line numbers drew as missing glyphs in the code font; they become spaces.
- **Verified live in a copy of `axum-service` (Claude Code, Chris's sign-in, a few short prompts):**
  - Add… listing `src/main.rs`; the prompt sent with it (the card showing 📎 main.rs);
  - Claude editing the file (the diff card) while a second prompt waited as "Queued" with its ✕, then went and was answered;
  - the changes bar "1 file changed +1 −0", then Undo All restoring the file's first line (checked on disk);
  - "2% of context";
  - the session menu's Rename… saved to `agents.json`;
  - Configure Agents… opening the AI Agents page; turning Codex on adding it to the panel (saved to the temporary state's `settings.toml`);
  - Add to Agent Chat from the editor opening a session with a `main.rs` chip.
- **Verified by tests:**
  - `revert` (whole, partial, two edits last first, a made file, ambiguous or changed text refused);
  - custom commands' words;
  - attachments' chips and blocks;
  - a session end to end with a stand-in agent in shell: a prompt typed while it starts and one while it works, queued and sent in turn; the selection embedded in the first only; usage, commands, slash hints and completion; the change kept once; Undo All; rename; delete closing the tab;
  - agents turning on and off and the custom command;
  - a selection's lines; each new agent's command;
  - fmt, clippy, all tests, the three verifiers.
- **Not verified:** Codex, Gemini CLI and OpenCode live (none is installed here, and they need their own sign-ins); slash hints and Delete… with Claude itself (they're covered by the stand-in agent's test); a selection attached through Add… or Add to Agent Chat live (my scripted selection didn't take; the line mapping is unit-tested).
- **Still not done:** the plan as a live checklist widget (it's a card replaced as it changes); images in prompts; one review for several files (each opens its own diff tab); the Settings page lets you turn agents on and off but not reorder them.

### D-262 · The agents' UI laid out as JetBrains Air's (user)
- **What (Chris: "align the UI to be closer to the Air UI", with screenshots of its Agent Sessions window, a new session, a session with a transcript, and its Structure window):**
  - **Agent Sessions** (the tool window, renamed): a New Session split button (the default agent's icon: the last session's agent if it's on, else the first that can start; ▾ lists the agents that are on, greyed with why one can't start, then Configure Agents…). Under it, the project as the tree's root ("proj  Opened as project") with its sessions (agent icon, title, "2m"/"4w"). Settings at the bottom. The agents' status rows and buttons are gone.
  - **The chat tab:** titled with the session's title (not "Claude Code: …") and the agent's icon; the tab spins while the agent works (`Document::icon`, `Document::working`).
    - Empty, the composer is centred, at most 640 px wide, with the project above it and the agent, model and mode under it.
    - With a transcript: a header (the project, the Git branch, and "Review Code +a −r" in green and red with ▾ for Review Code or Undo All Changes) over the transcript, with the composer at the bottom.
    - The composer box: its border turns the focus colour while the field has focus; + (add context) at its bottom left and ↑ (■ while working) at its bottom right inside it; flat model and mode pickers under it (`PopUpButton::flat`, new in the kit), the context used at the right. Air's account label has no counterpart.
  - D-261's changes bar under the transcript and the Add…/Send buttons are gone (moved as above).
- **Kept different:** the field still uses the code font. The editor lays text out on a fixed character grid (caret, clicks and wrapping use one cell width), so a proportional font needs editor work. Air's "Local" (where the agent runs) is left out: agents only run locally here. Air's Structure view of a session (its turns as a tree) isn't done.
- **Verified:** snapshots in a copy of `axum-service`:
  - the empty session centred;
  - a live turn with Claude Code (the header with `main` and "Review Code +1 −0", the transcript, the bottom composer with Opus 5.5 and Auto, 2% of context);
  - the Agent Sessions window and its ▾ menu.
- **Tests:** the stand-in agent's session now also checks the empty layout switching over and ↑/■, plus the short times. fmt, clippy, all tests, the three verifiers.

### D-263 · The left column's gap closes with the pane closing (user)
- **What (Chris: "When both Project and Structure are open and I collapse project the animation jumps at the last second as if accounting for the gap between the two panels"):** when the other pane hides (`set_flex_visible`, D-220), the sized pane (Structure) grew on a spring to the split's length *including* the gap. So it stopped 6 px short, the gap's width, for the spring's tail (about 15 frames), and the gap vanished in one frame at the end. Opening Project again had the mirror jump: the gap appeared whole on the first frame. Collapsing a sized pane already closed its gap with it (D-110); this path didn't.
- **Fix:** while the other pane slides, the spring runs over the sized pane plus a whole gap, ending at the split's length plus the gap. The gap is whatever room is left above, at most its width, so it narrows to nothing as the other pane does and opens from nothing as it comes back. A reversal mid-slide and `set_pane_visible` during it convert the spring's value back.
- **Verified:** the split's test now checks every frame both ways (the gap is 6 px, or all the room left when there's less) and that the last step is small. With the fix switched off, it fails exactly as described: Structure stops 6 px short for 15 frames, then jumps. fmt, clippy, all tests, the three verifiers. Not watched live: animations don't show in snapshots.

### D-264 · The chat log as OpenIDEA's: folded work, shimmer, references, artifacts, limits, the Changes sidebar (user)
- **What (Chris: "check the implementation of agent chats in OpenIDEA… obscures actual commands being run behind a sort of 'pending' section… keep the actual log filled with actual responses… references and artifacts… shimmering text… the context limit percentage, 5 hour limit and 7 day limit bars, as well as session length"; then "I also really like the 'Changes' sidebar from OpenIDEA"):** OpenIDEA's session view (`src/features/agents/session/*`, read for this) ported to the kit.
- **The log** (`agents/log.rs`): the transcript is now a model (`Entry`) and rows worked out from it, kept in step with the widgets by `Log::sync`, which rebuilds only rows whose inputs changed (a streaming reply is updated in place).
  - Two or more consecutive steps (thinking, tool calls) are one folded line, "Edited 2 files · Ran 3 commands · Read 4 files +12 −3", with OpenIDEA's words and order; it shimmers while it's the running end, with what's running now.
  - A finished turn folds its work between your message and its last reply into one line with "N messages" and the turn's duration. It doesn't fold while running, when nothing came before the reply, or when an error or an unanswered question is inside it. A turn whose body is one run opens straight to its steps.
  - Open, steps are lines (a kind icon, the title with the project's path removed, +a −r, duration from a second, ✓ or ✗) that open to their diffs (Review, Undo) or output.
  - Your messages are right-aligned bubbles; replies are plain Markdown; a finished turn's final reply is signed "14:05 · 1m 12s"; a working line ("Thinking…", "Running a command…", with its elapsed time) ends the log while the agent works. Answered permissions stay as "Allowed: …" or "Rejected: …". The log is a centred column up to 900 px.
  - Replayed history (a reopened session) has no times; it shows none.
- **Shimmer** (`kit::widgets::Shimmer`, `ShimmerText`): OpenIDEA's CSS gradient (`#8c8f95` → `#d1d3d9`, a band a fifth of a gradient three times the text, 2 s a sweep) as clipped strips of the line in eased colours, so no new primitive. It redraws only its bounds, about 30 times a second, and only while active.
- **References and artifacts**, as OpenIDEA finds them: issues, pull requests, commits and discussions linked on GitHub or GitLab (newest first); websites from your and the agent's words (from tool output only dashboards and docs: Grafana, Sentry, Notion…; badges, registries and specs left out); documents (Markdown, PDF, images, notebooks…) the agent wrote, read (standalone formats) or named in backticks that exist, but not boilerplate (capitalised Markdown such as README, licences) or anything in hidden, dependency or build folders. They show as pills ("1 Reference", "2 Artifacts") above the composer; each is a menu by section with Open, Copy Link/Path and Add to Message. OpenIDEA also fetches titles with `gh api`; that isn't done.
- **Meters** under the composer: context ("28.2k/1M", a 36×4 bar, "2%"), each account limit ("5h" 76 %, "7d" 10 %), cost ("$0.14") and time worked ("3m 05s"); they wrap to their own line when narrow. **Where the limits come from:** OpenIDEA runs the Claude CLI and reads its `rate_limit_event`s. The ACP adapter we use passes each one on in a `usage_update`'s `_meta["_claude/rateLimit"]` (`unifiedWindows.five_hour` and `seven_day`, utilization 0–1, `resetsAt`). `oxide-acp` keeps a usage update's `_meta` and cost; `AgentContribution::limits` reads its agent's own `_meta` (the platform names no agent), and `oxide-agent-claude` reads Claude's (both its shapes). No API is called and no credentials are read. Limits are kept per agent: every Claude session shows the account's. Reset times are kept but not yet shown (OpenIDEA puts them in a tooltip).
- **The Changes sidebar** (`agents/panes.rs`), at the chat's right in a split (280 px, dragged wider or narrower):
  - "Changes · N files", Rollback All and Hide; Whole Session or Last Turn; "Since the session started +a −r".
  - Each file's name coloured by what happened (new green `#73bd79`, modified blue `#70aeff`), its folder muted, its +a −r at the right in green and red (`TreeView::set_detail_colors`, new).
  - Double-click shows the file's diff. Its menu has Show Diff, Open File and Rollback…; rollbacks are confirmed and Local History keeps the current text.
  - It shows once there are changes unless you hide it; Review Code in the header shows or hides it.
  - **Different from OpenIDEA's:** its changes come from the agent's reported edits (D-261), not git and snapshots, so edits made by shell commands aren't listed. It has no worktree Accept or group-by-commit.
- **Fixed on the way:** OpenIDEA's boilerplate list named `CLAUDE.md` and `.claude/`, which the boundary test refuses in a platform crate; the rule is generic instead (capitalised Markdown, hidden folders). The composer's "Working…" went: the working line says it.
- **Verified live in a copy of `axum-service` with Claude Code:**
  - a turn that read, ran and wrote folded to "Edited 1 file · Ran 1 command · Read 1 file +3 −0 10s", the reply signed "03:23 · 10s";
  - mid-turn, the run's summary and the working line shimmered ("Running a command… 11s"), the tab spun and ■ showed;
  - the 5h (75–77 %) and 7d (10 %) bars, cost and time from the adapter;
  - 1 Reference and 2 Artifacts pills, the Artifacts menu (Files ▸ notes/plan.md);
  - the sidebar listing plan.md +3 −0;
  - a reopened session folded, opened to its three steps, and the edit opened to its diff with Review and Undo.
- **Tests:** grouping and folding; the summary's words; durations; URL, reference and artifact finding; meters and token formatting; Last Turn; the shimmer's sweep; Claude's limits (both shapes); the usage update's `_meta` and cost; the stand-in agent's session (the sidebar showing, both turns ended). fmt, clippy, all tests, the three verifiers.
- **Not done (OpenIDEA has them):** reply and message actions (Copy, Edit, Retract, Fork); "Jump to Latest"; lazy loading of long histories; the context popover's breakdown and Compact; the thinking body's fade while it streams; per-command exit-code badges; reference titles from `gh`; tooltips on the meters (reset times); Accept for worktrees.

### D-265 · The rest of OpenIDEA's chat log: message actions, fork, Jump to Latest, long histories, the context menu, meter tooltips, the thinking tail, exit codes, reference titles (user)
- **What (Chris: "let's get the next batch of OpenIDEA features in (Not ported yet)"):** D-264's list.
- **Message actions:**
  - The latest answer keeps Copy, Quote Reply and Fork in sight, after its time; any message has its actions on right-click.
  - Your messages: Copy, Edit (back into the prompt, without the attachments' line), Run Again (sent again, or queued).
  - Replies: Copy, Quote Reply (quoted into the prompt).
  - **Fork** sends `session/fork` (the adapter offers it, `sessionCapabilities.fork`); the copy opens in a new tab with the log carried over, and is remembered at once.
  - **Retract, and Edit or Regenerate that rewrite history, aren't possible yet:** the adapter forks at a message only through cursors (`cursor_update`), which it sends only to ACP v2 clients; we speak v1. Edit therefore makes a new message rather than replacing the old one.
- **Jump to Latest:** shows beside the pills, right of the composer's top, while the log is scrolled up; it scrolls to the end, which then follows again. Sending also goes back to the end. It doesn't float over the log as OpenIDEA's does: the log is blitted as it scrolls, and anything fixed over a blitted rect would move with it.
- **Long histories:** the last 40 rows show at first, with "Show N earlier rows" above. Scrolling to the top (or that click) adds 40 more, keeping what's on screen in place (`ScrollView::keep_position_from_end`, new in the kit).
- **The context meter** opens Show Context Usage (`/context`) and Compact Session (`/compact`), sent as prompts. OpenIDEA's popover with a category breakdown needs a CLI control request (`get_context_usage`) that the adapter doesn't offer; Claude Code's `/context` answers in the log instead.
- **Meter tooltips:**
  - context: "Context window: 27.2k of 1M tokens used…";
  - each limit: "5-hour limit: 10% used, resets in 2h 51m" (from `resetsAt`);
  - cost and time worked.
- **The thinking tail:** a streaming thought shows its last four lines under its line, older ones fainter (OpenIDEA's top fade).
- **Exit codes and terminal output:** OxIDE now declares the terminal extension (`clientCapabilities._meta.terminal_output`, as Zed's agents use). The adapter then reports a command's output and exit code in its tool calls' `_meta` (`terminal_output`, `terminal_exit`). A command's line has a badge ("exit 0" green, "exit 1" red), and opened shows `$ command` and the output.
- **Reference titles:** `oxide_git::forge` asks `gh api` for an issue's or pull request's title and state, or a commit's subject, ten at a time on a worker thread. The menu shows them: "Issue a/b#3 · Title (open)". Without `gh`, a sign-in or the network there's no title.
- **Not ported:**
  - Accept for worktrees: OxIDE doesn't run agents in worktrees.
  - Thinking, tool rows and replies don't animate in (OpenIDEA's 180 ms rise): the kit has no per-widget opacity.
- **Verified live with Claude Code in a copy of `axum-service`:**
  - the latest answer's "09:52 · 10s Copy Quote Reply Fork";
  - `ls` "exit 0" and `false` "exit 1", opened to "$ false / Exit code 1";
  - right-clicking a reply (Copy, Quote Reply, Fork Session);
  - Fork opening "Fork of …" with the log, listed in Agent Sessions;
  - the context meter's menu.
- **Not verified live:**
  - tooltips (a snapshot can't hover long enough);
  - the thinking tail, Jump to Latest and loading earlier rows in the app (no long or slow enough session in the runs), though tests cover the latter two;
  - reference titles (`gh` isn't installed here; its URL parsing and output are tested).
- **Tests:**
  - the terminal `_meta` decoded and applied;
  - keeping position while rows are added above, and Jump to Latest (kit);
  - 40 rows and "earlier", the latest reply;
  - Edit and Run Again with the stand-in agent (a third prompt sent);
  - limits' reset countdowns;
  - GitHub item parsing.
  - fmt, clippy, all tests, the three verifiers.

### D-266 · Groups: part of a frame drawn as one image, at an opacity and offset; rows fade in (user)
- **What (Chris chose option 2 of two: "It's the more complete solution"):** D-265 said the kit couldn't fade a widget. It could have; it lacked the means. The options were:
  1. lower each primitive's alpha while a group is open: cheap, but a widget's overlapping parts show through each other as it fades;
  2. draw the widget into a texture of its own and composite that once, as browsers do `opacity`: exact, at the cost of a new primitive.
  Chris chose 2.
- **The renderer** (`oxide-render`, a new primitive per rendering.md §9):
  - `Scene::push_group(bounds, opacity, offset)` / `pop_group`, nesting, recorded as which group each layer belongs to (`Group`).
  - The renderer draws a group's layers into a texture the target's size and format (one per nesting depth, cleared to transparent), so primitives keep their positions, clips and scissors and the quad and glyph shaders are unchanged.
  - `group.wgsl` composites it into the parent: within its bounds moved by its offset (whole device pixels), clipped, times its opacity, blended premultiplied.
  - Partial redraws work as before (the group's pass and its composite both use the damage scissors).
  - Backdrops inside a group blur what was there before the group.
  - Textures are let go after 240 frames without a group.
- **The kit:**
  - `Widget::composite() -> Option<Composite { opacity, offset }>`: the tree wraps such a widget and its children in a group (bounds: its frame and overdraw).
  - `FadeIn`: a container whose content fades in rising 4 px over 180 ms, eased out (OpenIDEA's `entryIn`); `hold` pins it for verifiers.
  - Widget timers and `get_mut` now invalidate a widget's `overdraw` margin as well as its frame. kit-spike's verifier caught this: a fade lowered 2 px left 1,122 stale pixels under the row when moved on with `get_mut`.
- **The chat log:** rows new at its end fade in; rows rebuilt in place (a status changing, a fold, a turn's footer) don't.
- **Fixed on the way (a D-265 bug):** a streaming reply wasn't updated as it streamed. Wrapping messages in their right-click holder put the Markdown view one level deeper than the in-place update looked, so the text stayed at its first chunk until the turn's end rebuilt the row. It now finds the view at any depth; a test covers it, through the fade too.
- **Measured** (2400×1520, 2,000 quads, a 600×200 group at half opacity, GPU waited, 200 frames): median 0.43 ms with the group and 0.45 ms without, p95 0.61 and 0.52 ms. That's within noise. Memory: a target-sized texture (about 14.6 MB) per nesting depth while groups are drawn.
- **Verified:**
  - GPU tests (`oxide-render/tests/group.rs`): a group at full opacity draws the same pixels as without one, text included; at half, the blue square over the red shows half blue and half grey, with no red through it; offsets move and nested opacities multiply; bounds and clips limit the composite; a partial redraw matches the full frame; a frame of only a group is still cleared.
  - kit-spike's verifier: a row inserted half faded, then at ¾, scrolled a pixel, then in place, all at 0 differing pixels, as are all three verifiers' other steps.
  - The log's test (streaming in place, new rows fading, rebuilt rows not).
  - A live session's rows drawn in full once faded. A snapshot can't catch a fade mid-way; the verifier steps cover that.
  - fmt, clippy, all tests.
- **Not done:** the stripes' dimming (D-249) still lowers alpha by hand; it could use a group, but needs none (its parts don't overlap). Reduced-motion (the OS setting) isn't read: fades always play.

### D-267 · Agent sessions in worktrees of their own (user)
- **What (Chris: "that sounds like a good feature to pull in", on my explanation and recommendation):** OpenIDEA's worktree tasks. A session works in the project folder (Local, the default) or, chosen per session, in a git worktree of its own. An agent there can't touch your working copy, and several can work at once; its work comes over when you accept it.
- **Choosing:** the picker above a new session's prompt, Local or New Worktree (Air's "Local" picker, left out in D-262). It's shown in a git repository only, and only until the first message.
  - New Worktree makes `git worktree add -b oxide/agent-<time>` from your current commit, in the project's state folder (never the project), off the UI thread ("Creating worktree…").
  - The session then starts there (ACP's `cwd`), in the project's place in the repository when the project is a subfolder of it.
  - The header shows the worktree's branch.
  - Back to Local removes the worktree.
  - Sessions remember their worktree (`agents.json`) and load there again.
- **Builds:** profiles contribute the agents' environment (`Contributions::agent_env`). The Rust profile sets `CARGO_TARGET_DIR` to the project's `target`, so a worktree doesn't build from scratch; Cargo locks it, so builds in two worktrees at once take turns. The platform names no tool, as the boundary test requires.
- **The Changes sidebar, from git** (`oxide_git::worktree`), as OpenIDEA's grouped view:
  - "Uncommitted" (against the worktree's last commit, new files included) and "Committed" (each commit since the start with its files); files coloured by status, +a −r per file, group and commit; "oxide/agent-… vs 60ee4d0 +a −r".
  - It's read off the UI thread whenever the log moves on, so it catches what the agent did by shell commands too, unlike Local sessions' sidebar.
  - Double-click: the file against the worktree's start. Rollback (confirmed): the file back to the start, or deleted if it was new. Rollback All: `reset --hard` to the start and `clean`.
  - **Accept** (✓, confirmed): every file changed since the start is copied into your checkout through Local History (open editors take the new text; deleted files go to the Trash). Files you changed in your checkout since the worktree started are left as they are and named afterwards.
  - Review, Rollback and Accept run git on the UI thread: they're actions you take, and quick in practice; the refresh, which runs often, doesn't.
- **Cleanup:** deleting the session removes its worktree and branch (unless another remembered session, a fork, works in it). A worktree made for a tab closed before it was ready goes too.
- **Found on the way:** the session's record kept the id of the session first started in the project (before New Worktree was chosen), so reopening it failed ("Resource not found"). Switching places now forgets that id. The test checks the record is the worktree session's. A record made before the fix (in the temporary state used for checking) stays unloadable.
- **Verified live** (Claude Code, a temporary copy of `axum-service`):
  - New Worktree made `oxide/agent-…` in the state folder, the header showed it, and Claude wrote `notes/wt.md` there by a shell command;
  - the sidebar listed it under "Uncommitted 1 file +1 −0", and your checkout's `notes/` was untouched;
  - after reopening, Accept copied it into the checkout ("made in a worktree");
  - a new worktree session reopened with its history and branch.
- **Tests:**
  - `oxide_git::worktree` against a real repository: add, uncommitted and committed changes, counts, `show` keeping the last newline, rollback of a file and of all, removal with the branch;
  - the agents end to end with a stand-in agent in a real repository: the worktree made in the state folder, the session's `cwd` there, the record's id the worktree session's, git's changes in the sidebar, Accept bringing two files and leaving the one you changed, deleting the session removing worktree and branch.
  - fmt, clippy, all tests, the three verifiers.
- **Not done:**
  - Claude Code's own worktrees (the adapter marks them `agentWorktree`) aren't read.
  - Last Turn isn't offered for worktrees.
  - The grouping can't be switched off.
  - Files opened from a worktree have no language server (rust-analyzer serves your checkout).
  - Stale worktrees from sessions forgotten some other way aren't swept.

### D-268 · Resizing a chat: text shaped once, re-wrapped per width (user)
- **What (Chris: "resizing the window whilst on an AI chat tab is very sluggish and slow"):** measured headlessly (a chat tab of 20 turns, Markdown replies with code and lists, laid out and painted at widths 10 px apart):
  - layout took **4.66 ms median** per resize step, more than half of a 120 Hz frame, before the rest of the window;
  - **3.78 ms** of that was the Markdown views (`DocPopup`) laying themselves out again: 58 times for 40 views per step (taffy measures some at more than one width).
  - Each time, every paragraph was shaped afresh (parley: font matching, fallback, glyphs) and every code block re-shaped, though only line breaking depends on the width and code doesn't wrap.
- **Fix:**
  - `TextSystem::prepare_block` shapes a paragraph once into a `TextBlock` (parley's layout); `wrap_block` only breaks it into lines at a width.
  - `DocPopup` keeps each paragraph's prepared block and each code block's shaped lines across widths (per scale; cleared when its text changes).
  - In place, it remembers its size at the last four widths measured, and lays out at its frame's width when drawn (not whichever width was measured last).
- **After:** layout **0.49 ms median** (max 0.97) per step, 9.5× less; paint unchanged at 0.04 ms.
- **Verified:**
  - a prepared block wraps exactly as shaping afresh does (rows, clusters, glyphs, size) at several widths, back and forth;
  - an in-place view resized narrow, wide and narrow again has the frame and lines a fresh one has at each width;
  - the bench (`agents::tests::bench_resizing_a_chat`, ignored);
  - a snapshot of a reopened chat;
  - fmt, clippy, all tests, the three verifiers.
- **Not verified:** a live resize with `OXIDE_TRACE_STALLS`, which needs a session opened in a live window and the window resized by script. The cause and fix were measured headlessly. Other tabs re-wrap less text, but popups (hover docs) benefit too.

### D-269 · Markdown tables (user)
- **What (Chris: "Looks like table is missing from the markdown"):** `DocPopup` parsed Markdown without pulldown-cmark's tables, so a table showed as lines of pipes and dashes run together. It affected chat replies, hover docs and the editor's rendered doc comments.
- **Now:** tables are parsed (`Options::ENABLE_TABLES`) into a block of their own: column alignments, rows, the header row's cells bold.
  - **Laid out as OpenIDEA shows them:** a 1 px border round the table and between cells, rounded 3 px; the header on a faint tint; cells padded 4 × 8 px, left, centred or right as the table's `:---:`/`---:` say.
  - **Column widths:** columns are as wide as their widest cell when they fit. When they don't, each keeps up to 60 px and the rest of the room is shared by how much more each wants, its cells wrapping. Each cell is shaped once and only re-wrapped as the width changes (D-268).
  - **In the editor's fixed rows** (`render_rows`, D-215): each row's cells are padded to their column's width between bars, in the code font, so the columns line up.
- **Not done:** links in cells aren't clickable (they show as links), and inline code in cells isn't ⌘-clickable. A table wider than its room at 60 px a column is clipped rather than scrolled.
- **Verified:**
  - a test: a table parsed (header, alignments, bold header only); wide, its columns at their cells' widths; at 300 px it fits, its long cell wraps, its right-aligned cell ends at its column's right; in fixed rows, the bars line up;
  - live, a Claude reply with a four-row table: the header bold on its tint, borders, the right-aligned Stars column;
  - fmt, clippy, all tests, the three verifiers.

### D-270 · Slash commands in a lookup above the prompt (user)
- **What (Chris, a screenshot: "the slash command preview is totally borked lol"):** D-261's hints were buttons inside the prompt's box, a row per command with its description beside it.
  - Long names were squeezed and clipped by their buttons ("/update-confi", "/code-review" cut).
  - Descriptions ran past the box's edge.
  - Eight rows pushed the field down, and there was no keyboard: Enter sent the half-typed command.
- **Now:** the editor's completion lookup (`PopupList` in an overlay that takes keys first), above the prompt's box.
  - Each row is the command (what's typed highlighted), then its description's first line, muted and cut at 72 characters.
  - Names starting with what's typed come first, then names containing it, as Claude Code's own picker.
  - ↑↓ move, Enter or Tab completes the command into the prompt (`/rename `) without sending, and a click does too.
  - Escape or a click elsewhere dismisses it until the text changes. It shows only while the prompt has focus.
- **Verified:**
  - live with Claude Code: "/" listing its commands above the prompt; "/re" filtered and highlighted with ↓ moving; Enter on "/ren" leaving "/rename " in the prompt, unsent;
  - tests: the matching (starting before containing, none past a space or for a whole name, descriptions cut); the lookup shown while focused, dismissed by Escape and back as the text changes; completion;
  - fmt, clippy, all tests, the three verifiers.

### D-271 · The composer as wide as the log (user)
- **What (Chris: "have the composer have the same max width as the log"):** the log is a centred column at most 960 px wide, 30 px padding included (D-264), but the composer below it ran the chat's full width. Once a chat has a conversation, the composer's dock is now capped at the same width (`LOG_WIDTH`), with the same padding, so their edges line up. An empty chat keeps its narrower centred prompt (640 px, Air's).
- **Verified:** a snapshot of a reopened chat with the tool windows hidden: the composer's left edge on the replies', its right on your message's; all tests, fmt, clippy. Layout only, so no verifier ran.

### D-272 · The composer laid out as Air's (user)
- **What (Chris, a screenshot of Air's composer: "It should basically look exactly like attached pic"):**
  - **Above the box:** the pills sit 4 px clear of the log, each with a ▾.
  - **The box:**
    - the field is two lines tall (longer text scrolls in it);
    - under the field, inside the box: the model and the permission mode as dropdowns at the left (flat, with ▾; the mode with a padlock, shut for modes that ask first (Manual, Plan) and open for the rest);
    - at the right: the status, + (add context, moved from the left), and send, a filled accent-blue button (■ on grey while working).
  - **Under the box:** the agent and the branch at the left (the worktree's in a worktree session); the meters at the right, each bar first then its value ("▬ 2%", "▬ 5h 46%"). The context meter dropped its "27k/1M" label; its tooltip still has it.
- **The kit:** `PopUpButton::chevron()` and `set_icon` for flat pickers. New icons `lock.svg` and `unlock.svg`, OxIDE's own.
- **Not as in the picture:** the field's text is in the code font (the editor's fixed grid, D-262). Air's pull-request pill (#130) has no counterpart here yet.
- **Verified:** snapshots (a session with an artifact and a long prompt typed: the pill above, two lines, the pickers, + and the blue send, "Claude Code ⎇ main" under the box); fmt, clippy, all tests, the three verifiers.

### D-273 · Send looks disabled with nothing to send (user)
- **What (Chris, a picture of Air's: "Send button should look like this when not possible to send"):** with the prompt empty (or only spaces) and nothing attached, the send button has no fill, only a 1 px outline (`#393b40`), and its arrow at 40 %; clicks do nothing. Once there's text or an attachment it's the filled accent blue again. Kept current every frame from the prompt's text (read only while it's short: anything longer isn't blank).
- **Verified:** the stand-in agent's test (disabled with spaces, enabled with text); snapshots of both (cropped: outlined and dim, then filled blue); fmt, clippy, all tests, the three verifiers.

### D-274 · The prompt's pickers as Air's (user)
- **What (Chris, a screen recording of Air's model and permission pickers):** the flat `PopUpButton` (model and mode under the prompt) is muted at rest (`#9fa2a8` text, icon and ▾ at 75 %). When it's hovered, or while its list is open, it's bright (`#dfe1e5`) on a rounded (6 px) `#393b40` tint. Flat ones aren't focusable, like the prompt's other buttons and AppKit's borderless ones: a click left a blue focus ring around the trigger under its list and after choosing, which Air doesn't have. Accessibility still presses them. The menus' own look in the recording (the model list's search field; the modes' lock icon, bold name and muted description) wasn't asked for and isn't done.
- **How it knows its list closed:** the tree now remembers which widget opened an overlay (`EventCx::show_overlay`). However the overlay closes (a choice, Escape, an outside click, `close_overlay`), the tree calls that widget's new `Widget::overlay_closed(id)` and repaints it. Before, the trigger kept its overlay's id and found out only when next clicked. No polling.
- **Verified:** a unit test (a click opens the list and it's lit; closing the overlay clears it and repaints it); snapshots at rest, hovered, open (no ring) and after choosing from the list by keys (muted again, new title); fmt, clippy, all tests, the three verifiers.

### D-275 · The slash commands' lookup as Air's (user)
- **What (Chris, a picture of Air's: "Let's also update the slash dropdown"):** the lookup has a muted "Commands" header and a footer of key caps (↑ ↓ Navigate, ↵ Insert, esc Close). Each row is the command in the UI's bright text, then its argument hint in muted italics (`[<target>]`, `consent | revoke`; ACP's `input.hint`, now parsed as `oxide_acp::SlashCommand`), then its description, muted. It's at most 560 px wide, with ten rows before it scrolls.
  - Descriptions are cut with "…" at the row's end instead of at 72 characters.
  - A hint longer than 60 % of the row is cut too, so some of the description always shows. Air's lets `/code-review`'s run off the row behind a sideways scrollbar.
  - It opens under the prompt's line, as in the picture, and flips above when there's no room, which there isn't with the composer at the window's foot.
  - What's typed is no longer coloured in the names, as Air's.
- **How:** `PopupList` gained `PopupItem::hint`, `max_width` and `colors`. Text is cut by halving the character count, and a row's cut line is kept until the width changes. The header and footer are the workbench's, built around the list in the same overlay.
- **Verified:** a snapshot with Claude Code's commands (the header, hints in italics, long hints and descriptions cut, the footer); a unit test of the cutting; the agent tests (matching, the lookup shown, dismissed and completing); fmt, clippy, all tests, the three verifiers.

### D-276 · Focus as a border, eased; the chat header's hairline (user)
- **What (Chris: "When the composer is not focused it has a simple gray 1px border but when focused it is a 2px #3771E1 border actually, that should be the case for all focusable controls as a rule. When focusing on a focusable input there should be a very short animation between these states."):**
  - **The rule:** every focusable control has a 1 px grey border at rest and a 2 px `#3771e1` border while focused (`theme::FOCUS_RING`, was `#3d6185`). The change is eased out over 120 ms, both ways. It's retargeted from wherever it is when focus flips mid-way.
  - **Where:** text fields, search fields (still red with no match), buttons, pop-up buttons and checkboxes, plus the agent prompt's box (`Panel::focus_frame`, its owner saying when its field has focus).
  - **How it's drawn:** inside the control's bounds. Before, buttons, pop-ups and checkboxes drew a 2 px fill outside themselves (a 3 px overdraw); that's gone, so focusing moves nothing.
  - **Not covered:** content views (editor, lists, trees, terminal) keep showing focus by their selection colour and caret. A border round a whole editor or list isn't what "controls" means here, and IntelliJ doesn't draw one either.
  - **Also:** a one-device-pixel SHELL (`#26282b`) line divides the chat header from the log. It's a 1 px row under the header, hidden with it.
- **How:** `kit::focus::FocusBorder` keeps the target and when the change began. `draw` follows the control's focus, paints the border at the eased width and colour, and asks for a timed redraw of just its rect (8 ms) until the change ends, so idle stays at 0 %. `focus::set_instant(true)` skips the easing for the three verifiers: a step's partial frame and the full one it's compared with are painted a moment apart.
- **Not verified:** the verifiers check the end states only (instant), not frames mid-change. Mid-change, the control repaints its whole rect each frame, which covers everything the border draws.
- **Verified:**
  - snapshots of the prompt's box at rest (1 px grey) and focused (2 px blue);
  - the kit-spike frame with a focused button (2 px blue beside a 1 px grey one);
  - the hairline's pixels (one device row of `#26282b` at the header's foot);
  - unit tests (the easing, retargeting, end states; the hairline right under the header);
  - fmt, clippy, all tests, the three verifiers (0 differing pixels).

### D-277 · Who's speaking in the chat, bubbles that fit, a steady prompt, and files dropped on a chat (user)
- **What (Chris: "add actors to the chat log … a bold \"You\" above the message (right aligned) and the agent's name above their messages. … chat messages are using all available space, it should use only what it needs up to the max length. … when the input overflows … it shifts between scrolled to the end and scrolled to the top. … I cannot drag videos/images into the chat log."):**
  - **Actors:** each of your messages has a bold "You" above it at the right. The agent's name (its contribution's, e.g. "Claude Code") is bold at the left, heading what it did after your message (its work and replies), once it has done anything. It's one label per turn, not one per reply: a turn's steps and replies read as one answer. It's a log row of its own (`Row::Actor`), added by `with_actors` after the rows are worked out, so folding is unchanged.
  - **Bubbles fit their text:** `DocPopup::fit()` (embedded, but reports its widest line, not all the width it's given). Your bubble is as wide as its message, up to 80 % of the log's width, where it wraps. Replies stay embedded at full width (no background, so no visible difference).
  - **The prompt's scroll flipping:** `EditorView::reveal_caret` kept two lines of margin above and below the caret. The prompt is two lines tall (D-272), so no scroll position satisfied both sides, and each reveal jumped between the top and the end. The margin is now two lines or, in a view under five lines tall, half of what's left after the caret's line (half a line in the two-line prompt), so a position always satisfies both sides. The editor keeps its two lines.
  - **Drops:** the host never passed on winit's `DroppedFile`, so nothing in OxIDE took files from the Finder. Now `WindowDelegate::file_dropped(path, pos)` gets each file. On macOS the position comes from AppKit (`NSWindow::mouseLocationOutsideOfEventStream`), since a drag from another app moves no cursor events; elsewhere the last cursor position stands. The workbench gives it to `Agents::drop_file`: dropped on a shown chat (log or prompt), it's attached to that chat's next prompt as a chip, once.
- **Images and videos** go as any attachment does, an ACP `resource_link` to the file; the agent reads it itself (Claude Code reads images). Sending images inline as ACP `image` blocks (when the agent's `promptCapabilities.image` says so) isn't done. Nothing shows while dragging over a chat, and drops elsewhere (the editor) are ignored.
- **Not verified:** a real drag from the Finder. It needs a live window and a drag by hand (System Events can't drag files safely). The route from winit to the chat is tested from `file_dropped` down, and the AppKit position isn't covered by a test. The composer fix was tested headlessly, not by typing into a live prompt.
- **Verified:**
  - unit tests: a two-line view keeps its scroll on repeated reveals at the end and at the start (it fails without the fix: 40 → 20 → 40); fitted Markdown is as wide as "hi", and a long text wraps to its room; the agent's row after answered messages only, "You" and the agent's name in a synced log; a file dropped on a shown chat attaches once, and one dropped beside it or on a hidden chat doesn't;
  - snapshots with a stand-in agent (a shell script as the custom agent, in a temporary state folder and project copy): "You" over a bubble just wide enough for "hi"; a long message wrapping at 80 %; "Stand-in" over the work and reply;
  - fmt, clippy, the three verifiers (0 differing pixels);
  - all tests but `agents::tests::a_session_in_a_worktree`, which fails in the full workbench run (it passes alone) and fails the same way without this change.

### D-278 · A tooltip stays where it is while the mouse moves over its trigger (user)
- **What (Chris: "when hovering over one of the usage progress bars, a tooltip shows, but if you move the mouse it rapidly rerenders. I'd just keep it where it is until it hovers a new element."):** two causes.
  - **The tooltip took the hover.** Tooltips were hit-testable. At the window's foot (the meters), a tooltip goes above the pointer with its bottom edge 2 px below it, and a long one is pushed left over it. Moving up, or across a pushed one, put the mouse on the tooltip: the meter lost the hover, so the tooltip closed, and the next move found the meter again and, within the 250 ms grace (D-169), showed it at once at the new pointer. So it was redrawn on almost every move. `Tooltip` and `RailTooltip` now aren't hit-testable (as `ExpansionView`, D-230; AppKit's tooltips let the mouse through too). The tree already kept a tooltip while the hovered widget and its text stay the same, so it now stays put until the mouse is on something else.
  - **The meters were rebuilt.** Any new reading (the time worked ticks every second while the agent works) removed and re-added every meter, and a new widget closes the old one's tooltip. Now the same meters with new readings are updated in place (`Meter::set`), only those that changed repainted; a meter coming or going still rebuilds them.
- **Not changed:** a tooltip's text that changes while it shows (a limit's "resets in 3h 12m" ticking over a minute) still re-shows it. It's at most once a minute, and only on a mouse move.
- **Verified:**
  - unit tests: at the window's bottom-right corner, moving up and right over the trigger and into the tooltip's rect keeps the hover on the trigger and the same overlay in the same place, and leaving closes it (without the fix the hover goes to the tooltip); new meter readings keep the same widget, and a new meter rebuilds them;
  - fmt, clippy, the three verifiers (0 differing pixels);
  - all tests but `agents::tests::a_session_in_a_worktree`, which fails in the full workbench run as before this change (D-277).
- **Not verified live:** hovering the meters in a running chat.

### D-279 · Queued prompts on a tint, with Interrupt (user)
- **What (Chris: "add a slight background to queued messages, and a button to interrupt with it"):**
  - **The tint:** each queued prompt is a row on `#2b2d30` (a step up from the chat's `#1b1c1e`), rounded 6 px, padded 3 × 10 px, 4 px apart.
  - **Interrupt:** a text button before ✕ ("Stop the agent and send this now" as its tooltip), shown while the agent works. It moves that prompt to the front of the queue and cancels the turn (`session/cancel`, as ■ does). The turn ends as "Stopped", and the queue sends it next, as it sends any queued prompt once the session is free. The rest of the queue keeps its order behind it.
  - **Not shown while nothing runs:** a queue waiting on the session to start goes as soon as it's ready anyway.
- **Verified:**
  - the stand-in agent's session test: two prompts queued while it works, each row with one button; Interrupt on the second puts it first and sends `session/cancel`; the agent then gets them in that order (first, cancel, third, second);
  - a snapshot with a stand-in agent that works for 30 s: two queued rows on their tint, Interrupt and ✕ at the right;
  - fmt, clippy, the three verifiers (0 differing pixels);
  - all tests but `agents::tests::a_session_in_a_worktree`, which fails in the full workbench run as before (D-277).
- **Not verified live:** with Claude Code, that a cancelled turn ends promptly so the interrupting prompt goes at once. The stand-in ignores the cancel and ends its turn on its own.
- **Also learnt:** a headless snapshot's scripted input runs within `OXIDE_SNAPSHOT_WAIT`, so steps past it are dropped silently. D-277's second message wasn't lost to its commas; the wait was too short.

### D-280 · Stop beside Send, not instead of it; tooltips on flat buttons (user)
- **What (Chris: "stop should be a separate button so it's clear you can queue actions"):** while the agent works, ■ (grey) now shows just before ↑ (blue) rather than taking its place (D-272). ↑ stays where it always is, and it queues what's typed (its tooltip says "Queue (Enter): sent when the agent is done"; "Send (Enter)" otherwise). ↑ is still outlined and dim with nothing to send (D-273).
- **Tooltips on flat buttons (a fix to D-279):** the chat's `FlatButton` had no tooltips. Its `titled` sets only the accessibility name, so D-279's Interrupt had "Stop the agent and send this now" as its name and no tooltip, not the tooltip the entry says. `FlatButton::tip` now gives it a tooltip (also its accessibility description). Interrupt, ■ and ↑ use it, and Interrupt's name is "Interrupt" again.
- **Verified:**
  - the stand-in agent's session test: while it works, ■ and ↑ both show, ■ just before ↑, ↑'s tooltip saying it queues; once done, ↑ alone with "Send (Enter)";
  - a snapshot with a stand-in agent working and text typed: + then grey ■ then blue ↑ in the prompt's box;
  - fmt, clippy, the three verifiers (0 differing pixels);
  - all tests but `agents::tests::a_session_in_a_worktree`, which fails in the full workbench run as before (D-277).

### D-281 · A step's line is one line; finished steps aren't "running" (user)
- **What (Chris, a screenshot: a command's line, "python3 - <<'EOF'", with the tops of a second line of text showing under it):** a command's title is the whole command, so a script run through a heredoc has several lines. `FoldLine` drew them all in a one-line row, and the next line showed cut off under it.
- **Now:** a fold line's parts are one line each: the first line with anything in it, then " …" if more follows (`first_line`). The full command still shows when the step is opened (`$ command` and its output).
- **Also seen in the same snapshot:** while the agent went on after a command had finished, the working line still said "Running a command…" (it named the last step's kind whatever its status). A finished or failed step now reads "Thinking…", as the agent is waiting on the model again.
- **A slip in D-277's tests, fixed:** they named "Claude Code" in `oxide-workbench`, which `tests/profile_boundary.rs` forbids. It went unseen because `cargo test --workspace` stops at the first failing test binary, and `a_session_in_a_worktree`'s failure in the workbench's lib tests kept the boundary test from running. The names are now generic ("Stand-in", `make test`). Until that worktree test is fixed, run `cargo test --workspace --no-fail-fast` to see every binary's results.
- **Verified:**
  - unit tests: one line from a heredoc command, blank lines skipped, the line's label; the working label for a running and a finished command;
  - a snapshot with a stand-in agent that runs a heredoc command and keeps working after it: `python3 - <<'EOF' …` on one line with its ✓, nothing under it (taken before the working label's fix, so it showed "Running a command…"; that fix is covered by the unit test only);
  - fmt, clippy, the three verifiers (0 differing pixels);
  - all tests with `--no-fail-fast` (the boundary test included), but `agents::tests::a_session_in_a_worktree`, which fails as before (D-277).

### D-282 · A click on the background resigns focus (user)
- **What (Chris: "When clicking anywhere outside of a focused control should resign the focus."):** before, a click focused the nearest focusable widget under it, and if there was none, focus stayed where it was. The agent prompt kept its blue border (D-276) and caret after a click on the log.
- **Now (`WidgetTree::mouse_down`):** a click on nothing focusable that no widget handles resigns focus (the focused widget gets `FocusLost`), as does a click outside every widget.
  - **Kept:** a click a widget acts on keeps focus where it was, though the widget isn't focusable: ↑, +, the prompt's pickers, tabs, flat buttons. So you can attach, pick a model or send and keep typing. A click inside a popup keeps it too.
  - **Different from AppKit:** there a click on a non-focusable view leaves the first responder alone. This is the web's and Air's behaviour, which Chris asked for.
  - **Plain text in place** (an embedded `DocPopup`: chat messages) no longer claims clicks it doesn't act on, so a click on a message resigns focus. Links and ⌘-clicks on code still act.
- **Not verified:** each place in the IDE where a click lands on an unhandled background (a tool window's empty header, the status bar) now leaves no widget focused. Keys then go to the window and delegate only; an editor's own actions (⌘F) need a click back in the editor. That's what was asked for; say if somewhere should keep focus.
- **Verified:**
  - a unit test: a field focused by a click, kept through a click on a button that handles it, resigned (with `FocusLost`) by a click on the background;
  - snapshots of an empty chat: the prompt focused (blue border, caret), then grey with no caret after a click on the background above it;
  - fmt, clippy, the three verifiers (0 differing pixels);
  - all tests with `--no-fail-fast`, `a_session_in_a_worktree` included: it passed this time, so its failures (D-277) are intermittent, not certain in a full run.

### D-283 · Resizing the chat and streaming Markdown, measured (user)
- **What (Chris: "What can we do to improve the performance of resizing on chat interface (and therefor markdown in general)"):** measured before changing anything. New tools: the action bench's `resize:<px>` step (the window 1 px narrower then wider each frame through the real layout, paint and present) and `OXIDE_BENCH_DELAY`; benches `bench_resizing_a_long_chat` (agent-sized replies with headings, lists, code and a table, 1 px steps where the log re-wraps; D-268's bench steps 10 px from 1100, mostly above the log's 960 px cap) and `bench_streaming_a_long_reply`.
- **Measured (M-series Mac, 2× scale; a stand-in agent filling a session with 14 long replies):**

  | Build | Resize, frame CPU mean / p99 | Layout mean | Frames dropped (6 s at 120 Hz) |
  |---|---|---|---|
  | release | 1.79 / 3.09 ms | 1.34 ms | 8 of 1657 |
  | debug (as is) | 19.54 / 30.77 ms | 16.53 ms | 271 of 273 |
  | debug, dependencies `opt-level = 2` | 12.82 / 20.28 ms | 10.82 ms | 141 of 397 |
  | debug, dependencies 2 and ours `opt-level = 1` | 2.65 / 4.21 ms | 2.08 ms | 5 of 1265 |

  - Headless, the long chat's layout per 1 px step: median 1.33 ms, p95 3.52 ms; paint (scene) 0.07 ms.
  - Streaming a 7,466-character reply in 40-character chunks: 0.34 ms a chunk at first, 2.32 ms by the end (240 ms in all). Every chunk re-parses and re-shapes the whole message (`DocPopup::set_markdown` drops what was prepared), so the cost grows with the reply and the total with its square.
  - Builds: a full optimised debug build took 50 s (23 s plain). An incremental one after a one-line change in the workbench took 1.5–4.4 s optimised vs 1.7 s plain (single samples).
- **Conclusion:** in release, resizing is within budget. A debug build is about 11× slower, and most of that is OxIDE's own code unoptimised (optimising only dependencies left 12.8 ms a frame). Chris's running instance was a debug build.
- **Options, not yet chosen:** (1) `[profile.dev]` `opt-level = 1` with `[profile.dev.package."*"]` `opt-level = 2`: debug resizes near release, at the cost of a slower first build (Chris's call: it changes every debug build). (2) Streaming: keep each block's parse and shaping when its text is unchanged, so a chunk re-does only the last block or two. (3) Resize: skip re-wrapping messages far off screen (estimate their heights until they come into view); worth it only for much longer logs than measured.
- **Seen, not explained:** once, a 1.5 s input → present stall as the 14 replies arrived at once; it didn't recur in the next runs.

### D-284 · Full screen's title bar; queued prompts' icon buttons and Edit (user)
- **Full screen (Chris, a screenshot: the header ~265 px tall with its controls floating in the middle, and "I cannot get the traffic lights to show again"):**
  - **Cause:** going full screen, `title_bar` (D-190) deactivated OxIDE's constraints on the title bar's container, the title bar and the traffic lights, but left them out of AppKit's autoresizing (`translatesAutoresizingMaskIntoConstraints` false). So they had no layout at all. The traffic lights didn't come back when the bar slid down, and the height measured from it (frame − `contentLayoutRect`), which the workbench keeps clear, came out at about 265 px.
  - **Now:** as JBR's `resetCustomTitleBar`, those views take their frames from AppKit again. In full screen the host reports the header's own height (40, compact 32), since macOS slides its bar over the content rather than beside it. Leaving full screen re-applies D-190's layout as before.
  - **Not verified:** entering full screen live. It would have moved Chris's screen to a new Space mid-session, and this terminal can't click the window (no Accessibility permission). It builds; Chris to check with ⌃⌘F (the header 40 px, the traffic lights showing when the mouse is at the top, and back to normal on leaving). The branch widget still starts 78 px in (the traffic lights' room) in full screen, where they aren't.
- **Queued prompts (Chris: "the queued message has a literal \"Interrupt\" button, it should be an icon button with an upwards arrow. We also don't have the means to edit a queued message."):** each queued row ends with three icon buttons, each with its tooltip: **Edit** (a pencil; new `edit.svg`, OxIDE's own), **Interrupt** (↑, while the agent works; D-279's behaviour) and **Remove** (✕).
  - **Edit** takes the prompt out of the queue and puts it in the prompt box, its attachments back as chips, the field focused. Text already typed there stays, after it, so nothing is lost.
- **Verified:** tests (Edit: the queue, chips, text and focus; the session test: three icon buttons on each queued row); a snapshot of two queued rows with pencil, ↑ and ✕; fmt, clippy, all tests (`--no-fail-fast`), the three verifiers (0 differing pixels).

### D-285 · Pictures and videos into the prompt: Files…, paste, and drops checked (user)
- **What (Chris: "I can't attach video or pictures in the composer view."):** + listed only files open in editor tabs (and selections), so a picture or video on disk couldn't be attached that way, and ⌘V in the prompt pasted only text.
- **Now:**
  - **+ ▸ Files…** (always first, so + always offers something): the macOS open panel, any files, several at once, as a sheet on the window (`oxide_ui::choose_files`). Each file becomes a chip. It's begun on the next frame (`will_draw`, where the window is) and returns at once; AppKit's completion handler queues the paths and wakes the app. A modal `runModal` would re-enter winit's event handler, which panics on re-entry.
  - **⌘V in the prompt** (`EditorView::on_paste`, asked before the text paste): files copied in the Finder (arboard's `file_list`) attach. Otherwise an image on the pasteboard (`NSPasteboardTypePNG`, e.g. a screenshot copied with ⌃⇧⌘4) is saved as `oxide-pasted/pasted-<ms>.png` in the temporary folder and attached, but only when the clipboard has no text, so text copied with a picture of it (spreadsheets, some web pages) still pastes as text.
  - Images and videos go as any attachment: a `resource_link` to the file for the agent to read (D-277).
- **Drops (D-277) checked in the app:** `OXIDE_SNAPSHOT_INPUT` gains `drop:x,y,path`, sending winit's `DroppedFile` with the cursor there. A PNG and a `.mov` dropped on an empty chat's prompt became two chips. Still unverified: the AppKit side of a real drag. winit accepts only `NSFilenamesPboardType`, so a drag that offers only a file promise (as the screenshot thumbnail may) isn't taken at all. If Finder drags fail too, the position from AppKit is the next suspect.
- **Elsewhere:** Files… and pasted images are macOS only for now (no-ops elsewhere, D-003); pasted Finder files work wherever arboard reads file lists. A TIFF-only image on the pasteboard isn't taken.
- **Not verified live:** the open panel itself (it would open on Chris's screen) and pasting from the real clipboard (it's Chris's; tests use a stand-in).
- **Verified:** tests (pasted files attach; a pasted image is saved as a PNG with its bytes and attached); snapshots (+ showing Files… with nothing open; a dropped PNG and video as chips); fmt, clippy, all tests (`--no-fail-fast`), the three verifiers (0 differing pixels).
- **Dependencies:** `block2` 0.6 (objc2's blocks, already in the tree through winit) for the completion handler; more `objc2-app-kit`/`objc2-foundation` features. No new crates in the lock file.

### D-286 · Resizing Markdown: optimised debug builds, wraps kept while they hold (user)
- **What (Chris: "I am not at all pleased with the performance of resizing the window containing markdown output … I'm open to all things"; he took the recommendation: optimise debug builds, then re-wrap only what changes):**
  - **Measured first:** per 1 px step of the long chat (D-283), layout called `DocPopup::measure` 331 times and re-wrapped 18 of 27 messages whole. Re-wrapping was 1.34 of the 1.69 ms layout. Chris's running copy was a debug build.
- **Debug builds:** `[profile.dev] opt-level = 1`, `[profile.dev.package."*"] opt-level = 2`. A first full build takes about 60 s (23 s before).
- **Wraps kept while they hold:**
  - `TextSystem::wrap_block_stable` returns the widths a wrap holds at. Greedy breaking keeps its breaks from its widest line's content up to where some line could take the next line's first unbreakable stretch. Lines are measured without hanging whitespace (parley's fit test: `next_x - hanging <= max`). The stretch is under-estimated (the next line's leading ASCII letters and digits, which UAX #14 never breaks, else its first cluster), so the range is never wider than the truth. An emergency break (a word broken mid-way) gives none.
  - `DocPopup` keeps each paragraph's last wrap with its range and wraps again only outside it. In the long chat, 147 paragraphs a step reused their wrap and 38 re-wrapped; ranges averaged 38 px.
  - **Tables** were laid out again at every width (each cell wrapped twice). One that fit at its natural column widths now keeps its layout at any width as wide. Shrunk columns are laid out again.
  - **Laid-out lines are shared** (`Rc`) with what's kept, not copied each layout (paragraphs, code blocks, tables).
- **Measured (M-series Mac, 2× scale):**

  | | Before | After |
  |---|---|---|
  | Headless, long chat, layout per 1 px step (median / p95) | 1.36 / 3.50 ms | 0.38 / 1.98 ms |
  | Headless, D-268's chat (10 px steps) | 0.44 ms | 0.33 ms |
  | Live resize, release: frame CPU mean / p99; layout mean | 1.79 / 3.09 ms; 1.34 ms | 1.24 / 2.29 ms; 0.81 ms |
  | Live resize, debug build: frame CPU mean / p99; dropped (6 s) | 19.54 / 30.77 ms; 271 of 273 | 1.66 / 2.99 ms; 6 of 1668 |

  - The first step (paragraphs only, lines still copied, tables re-laid) gave just 1.36 → 1.20 ms median and a worse p95. The counters showed tables and copies were most of what was left.
  - Streaming a long reply is unchanged (0.37 → 2.33 ms a chunk); that's a separate fix (D-283's option).
- **Verified:** a test sweeping widths in half pixels (prose in Inter and a monospaced font; punctuation, hyphens, a URL, CJK, a code span, bold, a hard break): re-wrapping at a range's start, middle and end gives the same rows, height and width, over 1000 checks, most ranges a pixel or wider. Plus the Markdown tests (re-wrapping in place as a fresh one does), fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed in both full runs and passes alone, as before, D-277; it passed in D-282's and D-284's runs) and the three verifiers (0 differing pixels).
- **Not verified:** a real drag resize by hand; the live numbers come from the bench's `resize:300` (`request_inner_size` each frame), not AppKit's live-resize loop.
- **Revisit:** lay out only messages near the viewport (D-283's option 3) if long sessions still resize slowly.

### D-287 · The prompt's + menu as Air's: Reference a File (@) and Attach Image… (user)
- **What (Chris, a screenshot of JetBrains Air's + menu: "Reference a File (@)", "Attach Image…", "MCP Servers…", "Skills…", each with an icon):** the + menu is now two rows with icons, as Air's first two.
  - **Reference a File** (a paperclip, `@` as its key hint) types `@` at the caret (after a space if it follows a word), which opens the `@` lookup.
  - **Attach Image…** (a picture) is D-285's file picker, limited to images and videos by extension (`png jpg jpeg gif webp heic heif tiff tif bmp svg mov mp4 m4v webm`; `NSSavePanel::setAllowedFileTypes`, deprecated but enough for one filter without a UniformTypeIdentifiers binding).
  - **Dropped from the menu:** D-261's list of open files and selections. Open files head the `@` lookup, and a selection goes by the editor's Add to Agent Chat.
- **The `@` lookup:** an `@` at the start or after whitespace, up to the caret, opens a list of files under the prompt's line ("Files"; Air's look, as the slash commands' lookup, D-275). It lists the files open in editors (the active one first, filtered by name) and then project files as Go to File matches them (`Search::file_matcher`, the same index and scoring; names, or whole paths with a `/`), at most 20. Each row shows the file's name with its folder muted. ↑↓ move, Enter or Tab chooses, Escape or a click elsewhere puts it away until the token changes. Choosing removes the `@` token and puts the file on the prompt as a chip. `@` alone with nothing open lists the project's first files. It isn't taken inside a word (`me@host`).
- **Not done:** MCP Servers… and Skills…. OxIDE has nothing behind them yet (no MCP configuration is passed to agents; skills are the agent's own), so rows that open nothing would mislead. Asked Chris.
- **New icons:** `attach.svg` (a paperclip) and `picture.svg`, OxIDE's own, in the style of `arrowUp.svg`.
- **Verified:** tests (the `@` token found at the start, after a space, with a path, not past a space or inside a word; Reference a File typing ` @`, focusing the prompt; choosing a file removing the token and adding the chip); snapshots (the menu with both rows and their icons; `@car` listing `Cargo.lock` and `Cargo.toml`; Enter turning it into a chip; `@tod` listing `todos.rs` with `src/routes` muted); fmt, clippy, all tests (`--no-fail-fast`), the three verifiers (0 differing pixels), all on this change alone, in a separate worktree: another session's uncommitted work on the pills above the prompt (D-288) was in the tree and is left out of this commit.
- **Matching runs on the UI thread** on each change to the token (Go to File's own matching runs on its matcher thread). Fine for projects of thousands of files; move it there if a big project lags.

### D-288 · The references and artifacts pills as Air's (user)
- **What (Chris, a screen recording of Air's pills, "pay attention to colours + borders"):** the pills above the prompt ("1 Reference ▾", "71 Artifacts ▾") now match the recording's colours:

  | | Fill | Outline (1 px) | Text |
  |---|---|---|---|
  | At rest | none | `#2b2d30` | `#9fa2a8` |
  | Hovered | `#2b2d30` | `#393b40` | `#dfe1e5` |

  The icon and ▾ don't change. Corners are 6 px.
- **Before:** each pill was a filled, bordered panel (`#212326`, `#33353b`) around a flat button that laid its own `#393b40` tint inside the border on hover, with the text muted throughout.
- **How:** a `Pill` widget in `agents/panes.rs` (its title shaped in both colours, repainted on enter and exit), so `FlatButton`'s ▾ (`chevron`) went unused and was removed. Numbered D-288 because D-287 is another session's work in progress (`@` mentions).
- **Verified:** snapshots at rest and hovered, with pixels sampled (outline `#2b2d30` → `#393b40`, fill none → `#2b2d30`, the text's brightest pixel `#9fa2a8` → `#dfe1e5`); clippy, tests, the three verifiers.

### D-289 · Submenus open to the left without room on the right (user)
- **What (Chris: "If root context menus don't have space, can we have the new layers (child menus) appear on the left instead?"):** a submenu was placed at its row's right end with `Placement::At`, which only keeps an overlay inside the window. Near the window's right edge it was pushed back left over its own menu, covering the rows it came from.
- **Now:** `Placement::Cascade`, anchored on the parent menu's frame at the row's height. The submenu goes to the menu's right (overlapping it 4 px, `gap: -4`), else to its left if that fits, else whichever side has more room, kept inside the window. Its first row stays level with its row, moved up only to fit the window's height. A submenu's own submenus follow the same rule from it.
- **Verified:** a test (a menu at the left opens its submenu to its right, ending 4 px inside it; one at the window's right edge opens it to its left, ending 4 px inside); a snapshot of the editor's context menu at the window's right edge with Copy Path/Reference… open to the left; fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-290 · The Cargo tool window as RustRover's: a tree, a filter, scrolling (user)
- **What (Chris: "the cargo panel … is quite ugly, not filterable and is not scrollable"):** it was a column of labels ("name  version", then "    kind: name" per target) in a scroll view whose height nothing bounded, so it ran off the window's foot and never scrolled. It had no filter and no header controls.
- **Now (`oxide-profile-rust/src/window.rs`):**
  - **A tree** (`TreeView`, so it scrolls, has keys and type-to-search): each package with Cargo's icon and its version at the right; under it, its targets, each with an icon and a label for its kind (binary, library, test, bench, example, proc macro, build script). Packages start closed and stay as they were across syncs.
  - **A filter field** under the header ("Filter packages and targets"): keeps packages whose name contains what's typed (with all their targets) and packages with targets that do (just those). It ignores case, highlights the match in bold orange, and opens everything while filtering. Clearing it opens again just what was open before. Nothing matching shows "Nothing matches"; a failed sync shows why. Plain substring matching: the tree's type-to-search falls back to subsequences, which for 30 names starting `oxide-` matched nearly everything.
  - **Header controls:** Sync Cargo Project, Expand All and Collapse All (as the Project window's), then Options and Hide.
  - **Opening:** double-click or Enter on a target opens its source file (`src_path` from `cargo metadata`); Enter on a package opens its `Cargo.toml` (double-click expands it, as for any folder). Profiles had no way to open a file: `BackgroundTask::take_opens`, polled with the task, now asks the workbench to.
- **New icons**, OxIDE's own: `targetLib`, `targetBin`, `targetTest`, `targetBench`, `targetExample` (build scripts use the Build window's hammer). The kit's tree gains `TreeView::node_name`.
- **Not done:** dependencies under each package, and running or debugging a target from the window (RustRover's context menu). Both are natural next steps.
- **Verified:** tests (every package and target with versions, kinds and sources; the filter keeping matching packages or targets, ignoring case, highlighting; clearing it restoring what was open; "Nothing matches"; Enter on a target asking for its source); snapshots on OxIDE's own workspace (30 packages: the tree with versions; Expand All with target icons and kinds, running past the window's foot; `spike` filtered and highlighted; a double-clicked target open in the editor); fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the profile boundary test, the three verifiers (0 differing pixels).

### D-291 · The Cargo window's dependencies (user)
- **What (Chris: "Yes, let's do package deps"):** each package in the Cargo window (D-290) ends with a **Dependencies** folder (how many at the right) listing what it depends on: normal ones first, then build, then dev, each by name, with the crate icon.
  - **Each one's detail:** the version `Cargo.lock` resolved it to, else its requirement (`^1.40`; `path` for a path dependency without one), then how it's used if not as a normal dependency: `· dev`, `· build`, `optional`.
  - **Where versions come from:** `cargo metadata --no-deps` gives what's declared (name, requirement, kind, optional, a path dependency's folder), not resolved versions. Resolving would mean running metadata without `--no-deps` (a resolve, maybe the network) on every sync. `Cargo.lock`, next to the workspace's root (`workspace_root`), is read on the sync's worker instead: its `[[package]]` names and versions, line by line (`parse_lock`; no TOML parser for one thing). A name locked once gets that version. A name locked at several gets the one whose leading numbers the requirement names (`^0.8` → `0.8.5` over `0.7.3`), else the requirement is shown. Workspace members are in the lock too, so their versions show as declared.
  - **The filter** matches dependencies as it does targets: a package with a matching dependency stays, with the folder and just that dependency, highlighted. Packages matching by name keep all of theirs.
  - **Enter** on a path dependency opens its `Cargo.toml`.
- **Not done:** transitive dependencies (the folder lists only what each package declares) and features.
- **Verified:** tests (dependencies parsed with kind, path and optional, sorted; the lock read, its own `version` line ignored; versions resolved, including picking among two; the folder's count, details and children; filtering by a dependency's name; what's open kept across a filter); snapshots on OxIDE's workspace (Expand All: editor-spike's 19 dependencies with locked versions; `parley` filtered to oxide-render ▸ Dependencies ▸ parley 0.13.0); fmt, clippy, all tests (`--no-fail-fast`), the three verifiers (0 differing pixels).
- **Seen, not changed:** long names are cut where the version column starts (the tree clips a label at its details).

### D-292 · Refresh in the chat's Changes sidebar (user)
- **What (Chris: "Let's add a refresh button in the changes section of the chat interface"):** the Changes sidebar's header has a Refresh icon (the IDE's refresh arrows) before Rollback All and Hide.
  - **A worktree session** (D-267): its changes are git's, asked again off the UI thread (before, only when the log moved on). Commits or edits made outside the chat show.
  - **A local session:** its changes are the agent's reported edits, which nothing re-fetches. Refresh checks them against the files and drops those undone outside the chat: a file whose text is again exactly what it was before the agent's first edit, or one the agent created that's gone again. Anything else stays listed, including files edited since and partial edits, which can't be shown undone for certain.
- **Verified:** a test (a kept edit stays; a created-then-deleted file and a file put back to its original text go; the counts follow); a snapshot of the sidebar's header with Refresh, Rollback All and Hide; fmt, clippy, all tests (`--no-fail-fast`), the three verifiers (0 differing pixels).
- **Not verified:** a worktree session's Refresh in the app. It sets the same flag that re-asks git when the log moves on, which `a_session_in_a_worktree` covers.

### D-293 · Room under the chat's composer (user)
- **What (Chris: "add a bit of padding to the bottom of the chat interface under the composer + usage rows"):** the dock holding the composer and the row under it (the agent, branch and meters) had 6 px below it, so the meters sat almost on the chat's bottom edge. It's 16 px now. An empty chat's centred composer gets the same room under it.
- **Verified:** a snapshot of a chat with a reply and a usage meter: 16 px from the meters' row to the chat's foot, the agent's row level with the Agent Sessions window's Settings; fmt, clippy, all tests (`--no-fail-fast`). Layout only, so no verifier ran.

### D-294 · A clock for queued prompts (user)
- **What (Chris: "let's use an icon instead of the word \"Queued\" in the queued messages"):** each queued prompt's row starts with a clock (new `queued.svg`, OxIDE's own, drawn in the muted grey the word used) instead of "Queued". It still says "Queued" as its tooltip and accessibility label (`LabeledIcon` in `agents.rs`, an icon with a name).
- **Verified:** a snapshot of two queued prompts while the stand-in agent works: the clock, the text, then the pencil, ↑ and ✕; fmt, clippy, all tests (`--no-fail-fast`).

### D-295 · Queued prompts cut only where their buttons begin (user)
- **What (Chris: "The label for queued messages is prematurely cut off. Only cut it off if it would be cut off by the icons."):** a queued row showed `title_of(prompt)`, the first line cut at 60 characters with "…" whatever the room. Now it shows the first line whole (and "(+n)" for attachments), cut with "…" only where the row's Edit, Interrupt and remove buttons begin.
- **How:** `Label::elide()` (kit): the label measures at its text's width, may shrink to nothing (its least width 0; a flex item otherwise won't shrink below its measured width), and when drawn narrower than its text, draws it cut with "…" to fit (`popup::elide`, the lookup's, now shared). The cut line is kept for the width and scale it was made at. A label with room draws as before. Call `elide()` after `with_style`, which replaces the style.
- **Verified:** a kit test (in a row 200 px wide beside a 60 px block, the label ends at the block and draws a cut line that fits and uses most of the room; at 900 px it draws its whole text); a snapshot of a long queued prompt cut right before its pencil and a short one whole; fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-296 · Queued prompts' buttons closer together (user)
- **What (Chris: "reduce the gap between the buttons on the queued messages"):** Edit, Interrupt and remove were three icon bars of one button each, 6 px apart in the row (32 px from one icon to the next). They're one `IconBar` now, its 26 px buttons side by side (26 px apart), its click index mapped to the action (Interrupt only while the agent works). The prompt's text gets the room back. `IconBar` gains `len`/`is_empty`.
- **Verified:** the session test (one bar of three buttons on each queued row while the agent works); a snapshot of a long and a short queued prompt; fmt, clippy, all tests (`--no-fail-fast`) but `a_session_in_a_worktree`, which failed as before (D-277).

### D-297 · The diff viewer, as IntelliJ's (user)
- **What (Chris: "Let's work on the diff view now, it's very lacking"; then, to the list of what it lacked, "Just do the whole thing"):** D-153's viewer was two panes with tinted lines, word highlights, a divider and synced scrolling, nothing else. Now:
  - **A toolbar:** Previous and Next Difference (icons, and ⇧F7 / F7 as IntelliJ's: bound before the debugger's Step Into, and handled only while a diff is the active tab, so F7 still steps into code elsewhere), a counter ("2 of 4 differences", "4 differences", "No differences") following the caret, and the options at the right.
  - **It opens at the first change**, the caret there, a third of the way down.
  - **Collapse unchanged** (on by default): stretches between changes fold to one row, "⋯ 23 unchanged lines", keeping four lines of context next to each change (none at the file's ends; at least two lines folded). A click anywhere on the row opens it, and the same stretch opens in the other pane. The editor gained labelled folds for this (`collapse_labeled`: a collapsed fold drawn as one quiet row with its label, not its first line). Scrolling and the divider go through each pane's line-to-row mapping (now public), so they stay right with folds.
  - **The scrollbars mark the changes** (`set_stripe_marks`; green, blue, red), under the error stripe's marks.
  - **Revert a change:** on an editable right side, a » at each change's top in the divider (lit on hover, with a tooltip, exposed as a button to accessibility) puts the right's lines back as the left's, as one undo step (`Buffer::apply_edits`).
  - **Unified viewer:** one read-only pane, each change's old lines (red) then its new ones (green), changed words brighter in each, both line numbers in the gutter ("old new"; the editor's new `set_line_labels`), syntax-coloured through the workbench's styler, unchanged stretches folded too. Next and Previous move through it the same way.
  - **Whitespace:** compared exactly, trimmed at lines' ends, or ignored. The texts are normalized line for line (so line numbers stay the texts'); whitespace-only differences inside modified lines aren't highlighted when it's ignored.
  - **Highlighting:** by words (as before), characters (`oxide_git::char_changes`, new beside `word_changes`), or whole lines only.
  - **Titles:** each side's says what it is and the file ("HEAD (Read-only) · src/main.rs", "Your version · src/main.rs"); unified, one title "old → new". Long titles cut with "…" (D-295).
- **Not done:** editing in the unified viewer (read-only, as a review); a » from right to left, or a ×, which IntelliJ shows where both sides are editable (here the left never is); the counter doesn't look past folds for the caret's place in a folded stretch.
- **A bug found by the tests:** reverting a change at the document's end, with no newline there, dropped its last character (an end-of-file special case that wasn't needed: the old lines' own text already ends as the old file does). Removed before committing.
- **Verified:**
  - tests: whitespace modes; highlighting by words, characters and lines; which stretches fold, with context; a diff opening at its first change, F7 and ⇧F7 stepping through three changes and stopping at the ends, "No differences"; folds in both panes, labelled, one opened in the right opening in the left, all opened with Collapse Unchanged off; » reverting a change in one undo step, and at the end of a file without a newline; the unified view's lines, both numbers and its pane shown; in the editor, a labelled fold as one row opened by a click far along it, line labels widening the gutter, stripe marks repainting only on change;
  - snapshots of a real diff (a temp git copy of the fixture: one line added, one modified with another added, a doc comment added): the toolbar "1 of 3 differences", both stretches folded and level, scrollbar marks, the » in the divider; the view picker; the unified view with "old new" numbers, red then green lines and brighter words; » removing the added line ("2 differences"); F7 twice reaching "3 of 3" with Highlight characters;
  - fmt, clippy, all tests (`--no-fail-fast`, `a_session_in_a_worktree` included), the three verifiers (0 differing pixels).

### D-298 · The shimmer's pace by length; a step's line cut with "…" (user)
- **What (Chris: "for the shimmer text, the 2s is very small for long text. Let's make it based on length, but also can we truncate the line in the `> Thing that is happening` text if it's cut off by the bounds of the interface?"):**
  - **Pace:** the shimmer's band crossed any line in 2 s (OpenIDEA's), so on a long line it raced. Now it travels at a steady 100 px a second (`shimmer::SPEED`; the band's whole path, the line plus a band's width each side), never under 2 s: a short line looks as before, a 300 px one takes about 4 s, a 900 px one about 11 s.
  - **Cut lines:** a step's line (`FoldLine`: the chevron, its parts, a badge, the time at the right) clipped its text at the right edge mid-letter. Now each part gets the room left. One that doesn't fit is cut with "…" to it (`ShimmerText::paint_within`, shimmering as before: the cut text is shaped once per brightness level, for that width), and nothing after it is drawn; an exit-code badge is drawn only if it fits whole.
- **Verified:** tests (the period grows with the line at the same pace, the band at the middle halfway through its own sweep; in a 260 px line, the first part whole and the long one cut); a snapshot of a running command's very long title cut with "…" before the chat's edge, the band crossing it; fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-299 · The diff viewer's speed, and smooth bands (user)
- **What (Chris: "Performance nose dives when we open the diff tab", "the curves are jagged - maybe need to antialias?", with a screenshot of IntelliJ's merge view):**
- **Measured first** (a temp git copy with `agents.rs` at 25 commits ago against today: 5,765 lines, 78 changes; scrolling by trackpad steps, `OXIDE_TRACE_STALLS`; release build):
  - Idle with a diff open: 0% CPU once settled. An earlier 9% was rust-analyzer's progress animation while it loaded, with or without the diff.
  - **Scrolling:** the diff's sync took 2–6 ms every frame, all of it in `EditorView::restyle()` on the right pane (3.3 ms mean): it re-queried the syntax layer for every visible row, every frame, whether anything had changed or not. A split editor's second view did the same (`sync_views`).
  - **Opening:** 119 ms on the UI thread, nearly all of it parsing and colouring the old text whole (`code_styler`) for the left pane (4,800 lines). The diff itself took 2.4 ms (0.3 to diff, 0.7 for highlights, 1.4 to fold).
- **Fixes:**
  - `EditorView::restyle_if_changed()` restyles only when the text or the styles' generation moved. `LineStyles::generation()` is new (default 0); the syntax layer's counts parses adopted (`DocSyntax::parses`) and new semantic token sets. Not for scrolling: drawing already styles each row it draws. Used by the diff's right pane and by split views.
  - The old side, both sides of a commit's diff, and the unified text are parsed on a worker (`Syntax::parser`, as Find in Files' preview), their rows styled as drawn (`static_styles`). The panes show plain text for the moment a parse takes. Up to 100,000 lines (the 5,000-line limit for colouring at all is gone).
- **After:** opening, 2.9 ms on the UI thread (was 121); scrolling, the diff's sync 0.07 ms a frame (was 2–6), a frame's CPU 2.2 ms mean, 1 frame dropped in 4 s.
- **Smooth bands:** the divider drew each band in 1 px columns with hard edges, so eased edges stepped. Now each device pixel column is drawn solid where the band covers it whole, and its edge pixels at the share of them it covers (four samples across the column), so edges are anti-aliased with the renderer's quads.
- **Asked, not understood:** "It seems on the right side highlights" was cut off. Checked one guess: the diff's tints don't show in the file's own tab (the right pane is a view of that document); they don't. Asked Chris what was meant.
- **Verified:** a test (restyling queries the styles only on a new generation or an edit, not for scrolling); the measurements above before and after; snapshots (the left side coloured after its parse; an insertion's band with smooth edges, zoomed); fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-300 · The diff's one scroll and joined gutters; a growing prompt (user)
- **What (Chris):**
  - "Let's have the AI chat composer expand as we type up to a maximum of 5 lines." The prompt's field is as tall as its text's rows (wrapped rows count), from two (D-272) to five; past five it scrolls inside, as before.
  - "In the diff view the icons are way too small." The toolbar's arrows are now `arrowUp`/`arrowDown` (OxIDE's, filling their 16 px square; IntelliJ's `generalMoveUp`/`Down` drew a small arrow over a bar). The divider's » is a 16 px icon on a 20 px button (`revertChange.svg`, OxIDE's) instead of a 13 px glyph.
  - "The highlighted area for insertions, deletions, modifications should go through the line number gutter too." `EditorView::set_line_backgrounds_in_gutter` draws the line tints across the gutter, under the numbers; the left pane's numbers (now in the divider) are tinted the same way.
  - "Like in the JB diff view let's only have one scroll view, and when we get to an insertion or delete, we stop the smaller one until it's caught up." The panes now scroll as one:
    - Wheel and trackpad scrolling over either pane goes to the tab (`EditorView::set_scroll_sink`), which moves a single position along an **aligned layout**: unchanged stretches as they are, and each change as long as its longer side (in each pane's rows, so folds count).
    - At that position each pane shows its own row, so the shorter side of a change **stops** at its end until the longer one catches up.
    - The panes are aligned at their middles. A pane moved another way (the right's scrollbar, keys, going to a change) sets the position from where it is.
    - Only the right pane has a scrollbar (`set_track(false)` on the left).
  - "With two adjoined views we should have the line gutters again the same edge." The left pane has no gutter of its own (`set_gutter(false)`); the divider draws its line numbers, right-aligned against the bands (in the left's number style), so the left's numbers and the right's gutter meet at the divider, as IntelliJ's. Moving the editor's gutter to its right side would have touched folds, markers, breakpoints and hit testing all through the editor; this gives the same look.
- **Not done:** the left pane's folds can't be opened from a fold marker any more (it has none); its labelled rows still open with a click, in both panes.
- **Verified:** tests (a diff with 20 lines inserted halfway: scrolling in steps moves both together, then the left waits about 20 steps while the right passes them, and they end 20 rows apart; the aligned layout's stops and its mapping back; a scroll sink taking a pane's scrolling, the track's room given to the text); snapshots (the left's numbers in the divider beside the right's, tints through both gutters, the bigger » and arrows; a long prompt wrapped to four rows in a field grown to fit); fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-301 · The diff's gutters finished; a hairline under the header (user)
- **What (Chris):**
  - "the green insertion line doesn't make it into the line number gutter": a change with no lines on one side shows as a 2 px line between that side's neighbours. On the left it stopped at the text's edge, as the left's numbers are drawn by the divider (D-300). The divider now draws it across the numbers too, so it runs into the band. On the right, the editor already drew it through its gutter (D-300).
  - "Highlighting a line paints the highlighted background in the line gutter": the caret line's highlight (D-242) was drawn over a diff's tint in the gutter, so a changed line under the caret showed grey numbers and tinted text. The gutter's tint is now drawn after it, as the text's is.
  - "Can we get a hairline divider between menubar and editors": one device pixel of `theme::BORDER` under the header, the full width of the window, hidden with the header when there isn't one (headless). `Hairline`, the chat header's (D-276), moved to the kit (`kit::widgets::Hairline`) for both.
- **Verified:** a snapshot of a diff (an insertion on the right, a deletion on the left, a modification): the insertion's line through the left's numbers into the band, the deletion's through the right's gutter, the caret's line still green in the gutter, the hairline under the header; fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-302 · The Changes sidebar's tabs as Air's; a hairline under its title (user)
- **What (Chris, a picture of Air's "Whole Task | Last Turn"):** "The tabs in the changes Panel they should look like the provided picture and the background animates to new position. It should also take up the full width." and "Let's have a divider between the changes title and content."
  - **`kit::widgets::SegmentedControl`** (new): a rounded track (6 px) with a 1 px `#40434a` outline, the width it's given and 28 px tall, its options in equal segments. The chosen one sits on a `#2e2f30` fill inset 2 px, its label bright (`UI_TEXT`), the others `#96999f` (sampled from the picture). Choosing one slides the fill across, eased out over 150 ms, with timed redraws only while it moves (so idle stays at 0%; instant for the verifiers, as the focus border). The label nearest the fill is the bright one, so it changes halfway. Exposed as a tab list with each option a tab.
  - **The sidebar** uses it for Whole Session | Last Turn, the pane's full width less 8 px each side. It's made once and only told the mode on sync (it was rebuilt from buttons each time, which would cut the slide short).
  - **A hairline** (`Hairline`, `theme::SHELL`, as the chat header's) divides the sidebar's title row from the rest.
- **Verified:** a test (a click on a segment chooses it, calls back once, the fill partway along right after and there after 150 ms, the control the full width); snapshots (the control matching the picture with Whole Session chosen, then Last Turn after a click; the hairline). A headless snapshot can't catch the slide mid-way (it renders frames until its wait ends), so the slide itself is covered by the test only. Plus fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277), the three verifiers (0 differing pixels).

### D-303 · The Changes sidebar's title row as tall as the chat's header (user)
- **What (Chris: "make the Changes title container the same size as the AI titlebar"):** the Changes sidebar's title row was 32 px, the chat's header 36 px, so their hairlines (D-276, D-302) didn't line up across the split. Both now use one constant, `HEADER_H` (36 px).
- **Verified:** the agent test lays the chat out with the sidebar showing and checks the two rows' frames (same top, both 36 px); clippy, tests, the three verifiers.

### D-304 · No hairline under the window's title row (user)
- **What (Chris: "remove the one under the traffic lights"):** D-301's hairline between the window's header and the editors is gone; the islands' gap separates them, as before. The chat header's hairline (D-276) and the Changes sidebar's (D-302) stay.
- **Verified:** a snapshot (no line under the title row); fmt, clippy, all tests (`--no-fail-fast`; `a_session_in_a_worktree` failed as before, D-277).

### D-305 · A compaction is a line in the chat, not your message (user)
- **What (Chris: the conversation got compacted and the chat showed "a message from me that is just the compact prompt"; keep the messages, hide the prompt, show "Conversation was compacted"):** OxIDE's chat log is its own (live messages stay), but when Claude Code compacts, the adapter sends the summary it continues from as a `user_message_chunk`, so it showed as a bubble of yours. Now:
  - **OxIDE asks for compaction updates** (`clientCapabilities.session.compaction`, ACP's compaction RFD; `oxide-acp` decodes `compaction_update` as `SessionUpdate::Compaction { id, status, error }`). With it, claude-agent-acp (0.112, read from its source) reports each compaction as `in_progress` → `completed`/`failed`/`cancelled` instead of a "Compact conversation" tool call, and a reloaded session replays the summary as a completed compaction in place (its messages from before the compaction are replayed too, `readHistoryAcrossCompactions`).
  - **The log has a `Compaction` entry:** a line across it between two hairlines, "Compacting conversation" shimmering, then "Conversation was compacted" (muted), "Compaction failed: …" (red) or "Compaction stopped". It stays in sight when its turn's work folds.
  - **The summary isn't shown:** live, the adapter still sends it as your message after the compaction starts. A user chunk while a compaction is the latest of the compactions and your messages is dropped (the adapter echoes none of your own prompts, so only another client's message, e.g. Remote Control's, could be dropped wrongly there; acceptable).
- **Verified:** a decode test; a test feeding a turn's updates (your message, a reply, the compaction in progress, the summary as your message, completed, a reply): one line, its status updated, only your message as yours, and the line shown when the turn folds; a snapshot with a stand-in agent doing that (the earlier message in the fold, the line, the reply, no summary bubble). The shimmering state isn't caught by the headless snapshot (it renders until its wait ends); the test covers it. Not verified against a real compaction (one takes a full context).
- **Revisit:** if other agents report compactions differently, or the adapter stops sending the summary as your message.

### D-306 · `a_session_in_a_worktree` no longer flaky
- **What:** the test failed in about two of three full runs of `oxide-workbench`'s tests (never alone), at `!git(["branch"]).contains("oxide/agent-")`. Deleting a session removes its worktree off the UI thread: the folder first, then `worktree prune`, then `branch -D` (`oxide_git::worktree::remove`). The test waited only for the folder to go, so under a loaded parallel run it looked at the branch in between. The code was right; the test now waits (up to 10 s, as before) for both.
- **Verified:** 8 full runs of the crate's tests, all passing (before: 4 failures in 6); `cargo test --workspace` passes as a whole again, so `--no-fail-fast` (D-277) is no longer needed to see every binary's results.

### D-307 · Streaming Markdown keeps the blocks that didn't change (user)
- **What (Chris chose D-283's option 2 from the "what's next" list):** `DocPopup::set_markdown` dropped every block's shaping and wraps (`prepared`) on each streamed chunk, so a reply's chunks cost more as it grew and the whole stream the square of its length. Now it parses the text again (cheap) and keeps `prepared` for the leading blocks that came out equal (`Block: PartialEq`); only the block that grew, and any after a change, are shaped again. Positions and the size are still laid out afresh, as before.
- **Measured (M-series Mac, release, 2× scale):**
  - The widget alone (`doc_popup::tests::stream_bench`, new, ignored: a 15,630-byte reply of 260 blocks in 24-byte chunks): the last 200 chunks **2.563 → 0.082 ms** a chunk (max 3.048 → 0.115); the whole stream 997 → 44 ms.
  - End to end (D-283's `bench_streaming_a_long_reply`: the log's sync, layout and paint, a 7,466-character reply in 187 chunks): the first tenth 0.34 → 0.26 ms a chunk, the last tenth **2.52 → 0.67 ms**, in all 268 → 81 ms. What still grows is the whole-text parse and the layout pass over every block; both are small at these lengths.
- **Verified:** a test streams a message (paragraph, list, code block, bold) in 7-byte chunks and checks it ends as one laid out at once (blocks, size, each block's position and height), that one more chunk re-shapes only the last block, and that changing an early block re-shapes from there; fmt, clippy, all tests, the kit verifier.
- **Revisit:** if replies get long enough for the parse or the layout pass to matter: parse from the last block's start, or estimate the heights of rows far off screen (D-283's option 3).

### D-308 · A three-way merge view for conflicted files (user)
- **What (Chris: "let's do all 4" of the next-up list, the third being a three-way merge view):** git's conflicted files could be seen (red in the Commit window) but not resolved in OxIDE. Now they open in a merge tab laid out as IntelliJ's Merge Revisions (yours | result | theirs).
  - **`oxide_git::merge`:** `sides` reads the index stages (`git show :1:/:2:/:3:path`; the base is empty when both added the file); `chunks` is a diff3: base→yours and base→theirs, changes that overlap or touch grouped (git conflicts on adjacent lines too), each chunk yours, theirs, both alike, or a conflict, with its lines in each version; `side_range` maps base lines through a side's changes; `mark_resolved` is `git add`.
  - **The tab (`oxide-workbench/src/merge.rs`):** three editors and two dividers. The result starts as the base, as IntelliJ's does, and is editable; chunk state is per side (taken or ignored), and a chunk's place in the result is found again after each edit by diffing the base against the result, so edits never desynchronise them. A conflict taking both sides puts the second after the first.
  - **Shared with the diff viewer:** `diff::Divider` now takes bands with their own colours (a merge's conflicts are red) and an `Arrows` setting (side, tooltip, an × under each arrow, a click callback) instead of the diff's request queue; the diff's behaviour is unchanged. A new `apply_change_left` icon («, the mirror of »).
  - **Entry points:** double-clicking a conflicted file in the Commit window, and Git ▸ Resolve Conflicts… (`git.resolveConflicts`: the conflicted file you're in, else the first). F7/⇧F7 step through unresolved chunks.
  - **Apply** writes the result into the open document if there is one (else the file), saves, runs `git add` off the UI thread, and closes the tab. Accept Left/Right apply a whole side.
- **Verified:** `oxide-git` tests (chunks by side, the same change on both sides, adjacent changes conflicting with shifted lines, reading a real conflicted file's stages and marking it resolved); tab tests (non-conflicting changes applied and the counter, a conflict taking both or one with the other ignored, a side that didn't change a chunk can't take it, chunks staying put after lines are typed above them, Apply and Accept handing back the right text, the line mapping between panes); snapshots of a real `git merge` conflict in a copy of `axum-service` (the three panes, tints, bands, », «, ×, counter "4 changes · 1 conflict"), then after Apply Non-Conflicting Changes and both sides of the conflict ("All changes have been processed"), then after Apply: `git status` shows the file staged with no conflict markers and both sides' lines in order. fmt, clippy, all tests.
- **Not done:** the panes scroll level by their middle lines rather than D-300's single aligned scroll; no word-level highlighting inside chunks; no "Resolve using Yours/Theirs" for binary files or deleted-vs-modified conflicts (`sides` fails for a side that's gone and the error shows as a notice); no conflicts list dialog for many files (Resolve Conflicts takes them one at a time).
- **Revisit:** the single aligned scroll and word highlights if merges are used much; a conflicts list when merges with many files come up.

### D-309 · The Problems window redone; the Git log's filters (user)
- **What (Chris: "let's do all 4", the fourth being the tool windows that hadn't had the Cargo panel's treatment, D-290):** I took snapshots of Problems, Git and Terminal next to IntelliJ's. Terminal already matched (tabs, +, the themed prompt), so I left it. Problems and the Git log changed:
  - **Problems** (`problems.rs`, rewritten): IntelliJ's File and Project scopes, as a File | Project `SegmentedControl` beside a filter field, over a `TreeView` (as the Cargo window, D-290) of files (their icons, as the Project tree's; path; "2 errors, 1 warning") with their problems under them (new `problem_error` and `problem_warning` icons; the message; `:line:col` at the right). The filter keeps problems whose message contains it, or every problem of a file whose path does, matches highlighted. A note says why nothing shows. Before, it was a flat list of the active file only, with text marks (● ▲).
  - **The Project scope needs every file's diagnostics:** `Analysis` dropped pushed diagnostics for files that weren't open (it looked for the document and returned). It now keeps them (`Analysis::checked`, by path; cleared when a file's list comes back empty), and the Project list puts open files' own (current, pulled) diagnostics over them. The project list is built only in that scope.
  - **The Git log's filters** (`log.rs`): IntelliJ's filter row over the log: Text or hash (message, author, a hash's start), Branch (what a local or remote branch reaches through the loaded commits' parents) and User; combined; `log::filtered`. Filtered, the graph joins only commits that show (else edges hang towards hidden parents). The menus' choices follow the log, keeping the one chosen.
- **Verified:** tests (problems' order, counts, places to go and depth; the filter by message and by file; the scope choosing the file or the project, the project list asked for only in that scope, the note; the log's filters by text, hash, author, branch reach, user and all together); snapshots in a copy of `axum-service` with errors in an open file and an unopened one and a warning in a third: File shows the open file's two errors with their icons; Project adds the unopened file's error and the other's warning, which the window couldn't show before; the Git window's filter row, then "ours" typed (one commit, no hanging edge), then "o" (two commits joined). fmt, clippy, all tests.
- **Not done:** IntelliJ's Date and Paths log filters; Problems' grouping by severity and its "Show warnings" toggles (the filter field covers most of it); the log filters work on the loaded 2,000 commits, not git's whole history.

### D-310 · Conflicts with no lines to merge: keep, delete, or a side (user)
- **What (Chris: "let's solve all those problems", D-308's and D-309's not-done list):** a file one side deleted and the other changed, or a binary one, made D-308's merge fail with a notice (`sides` needs both stages as text). `oxide_git::merge::conflict` now says what kind of conflict it is from the stages there are: text (the merge view, as before), deleted by you, deleted by them, or binary (a NUL in any stage). The others ask in a dialog, as IntelliJ does: Keep Modified or Delete for a deletion, Accept Yours or Accept Theirs for a binary file, and Cancel. `merge::resolve` settles it off the UI thread: `git checkout --ours`/`--theirs` then `git add`, or `git rm`.
- **Verified:** an `oxide-git` test makes a real modify/delete conflict, reads it as deleted by them with your text, and keeps yours; a snapshot of the dialog on a copy of `axum-service` whose README was deleted on the other branch; choosing Delete left it staged as deleted (`D  README.md`). fmt, clippy, all tests.

### D-311 · Problems: which severities, and grouped by them (user)
- **What (D-309's not-done list):** the Problems toolbar has IntelliJ's severity choices: a menu (Errors and warnings, Errors only, Warnings only) and Group by severity (a `Toggle`), which puts an Errors and a Warnings node (their icon and count) over the files, leaving one out when it has nothing. Both apply in either scope and with the filter.
- **Verified:** a test (errors only, warnings only, grouped with each node's count and depth, a group left out when the filter leaves it empty); snapshots of the toolbar and of the Project scope grouped (Errors 3 over two files, then Warnings). fmt, clippy, all tests.

### D-312 · The Git log's filters search the whole history; Date and Paths (user)
- **What (D-309's not-done list):** the log's filters only looked through the 2,000 commits loaded, and there were no Date or Paths filters. Now:
  - **`oxide_git::cli::log_query`** runs `git log` (ADR 0007's git) for a `LogQuery`: a branch (else `--all`), `--author` (as `Name <`, with `-F` so names with brackets work), `--since`, the text as `-i --grep` (fixed strings), and `-- paths`; at most 2,000 matches, by date. Text that looks like a hash's start (4+ hex digits) adds that commit if git knows it.
  - **The Git window** asks for it whenever the filter changes (`Request::Query`, the git worker keeping only the latest, so typing doesn't queue searches), and again when the history reloads; the answer shows if it's still for the filter on screen. While git looks, the loaded history filtered locally shows at once (as before), except with Paths, which needs git ("Searching…").
  - **Date** (All, Last 24 hours, Last 7 days, Last 30 days) and **Paths** (a field, comma-separated paths relative to the repository) join Text or hash, Branch and User.
  - **Text no longer matches authors**, so the instant local preview and git's answer agree (`--grep` searches messages; authors are the User filter's). This changes D-309.
- **Verified:** an `oxide-git` test on a real repository (text in any case, a hash's start, a branch, an author with brackets, a path, since a week, each as git finds them); the log filter test extended (Date at 24 hours, 7 days and 30 days; text not matching authors); snapshots of the filter row with all five, and of Paths `src/state.rs` showing the one commit `git log -- src/state.rs` lists. fmt, clippy, all tests.
- **Not verified:** a history over 2,000 commits (the git test shows the search is git's, not the loaded list's).

### D-313 · The merge view highlights the words that changed (user)
- **What (D-308's not-done list):** within each open chunk, the words that changed are brighter, as in the diff viewer (`oxide_git::word_changes`): in yours and theirs against the base; in the result, the base's words that a side would change (both sides' for a conflict). Blue for a change, a brighter red in a conflict. Whitespace-only words aren't lit. Taken or ignored, a chunk's highlights go with its tint. `EditorView::backgrounds` (new, read-only) returns what `set_backgrounds` set, for tests.
- **Verified:** a test (`2` lit in yours and `y` in theirs against `let x = 1;`; `x` and `1` in the result; none once the chunk is resolved); a snapshot of a real conflict (`shared_state`, `errors`, and `default`/`new`/`with_capacity` on the conflicting line). fmt, clippy, all tests.

### D-314 · The merge view's three panes scroll as one (user)
- **What (D-308's not-done list):** the panes kept level by their middle lines, each with its own scrollbar, so around a chunk whose sides differ in length they slid past each other. Now they scroll as one, as the diff viewer's two do (D-300): an aligned layout (`merge::segments`) where each chunk is as long as its longest side (yours, its place in the result, theirs) and the shorter panes wait at its end; one position along it (`rows_at`, `v_of`), at the panes' middle. Wheel and trackpad scrolling from any pane goes to the tab (`set_scroll_sink`); only the result keeps a scrollbar (`set_track(false)` on yours and theirs), and moving it, keys or F7 move the position. The layout follows the chunks' places in the result as it's edited.
- **Verified:** a test (a one-line chunk against a three-line one: the layout's lengths, the shorter sides waiting at the chunk's end, all going on together after it, positions and rows round-tripping); snapshots of a 300-line file where theirs inserted 30 lines at line 100 and both changed line 200: at the insertion, yours and the result wait at line 100 while theirs runs through its 30 lines, then all go on level (101 beside 131); at the conflict, all level (200 beside 230). fmt, clippy, all tests.

### D-315 · Structure says "Nothing to show" for a tab without structure (user)
- **What (Chris: "add a state for structure that's empty for when we are on a chat"):** with a chat (or a diff, a merge, or no tab) active, the Structure tool window kept the last file's symbols: its sync returned when the active tab wasn't an editor. Now the tree hides and "Nothing to show" (muted, centred, as IntelliJ's empty text) takes its place; a file's tab brings its tree back.
- **Verified:** a test (a chat's tab, then a file's, then none); snapshots (a new chat over `state.rs` with Structure open: "Nothing to show"; back on `state.rs`: its symbols). fmt, clippy, all tests.

### D-316 · Markdown files open beside a preview, with a view menu (user)
- **What (Chris: "implement a markdown editor/preview split and dropdown to choose view"):** as IntelliJ's Markdown editor.
  - **A language contribution, not a Markdown feature in the platform (D-070):** `LanguageContributions::previews` (`PreviewContribution { extensions, to_markup }`). `to_markup` gives the text as CommonMark, which the workbench's doc renderer (`DocPopup`) already draws for language servers' hovers and chat. `oxide-lang-markdown` contributes one for `.md` and `.markdown` (its text as is); Rust contributes none. Another language (reStructuredText, AsciiDoc) could convert its own.
  - **The tab:** a host (`Document::host`) holding a split, the editor and the rendered text (scrolling, padded), half each to start, the divider draggable. `Document::editor` stays the `EditorView`, so everything that reads the editor works unchanged; only showing, hiding and removing the tab use the host.
  - **The view menu** floats at the tab's top right (a `PopUpButton`): Editor, Editor and Preview (the default, as IntelliJ's), Preview. The editor alone hides the split's preview; the preview alone hides the editor and fills the tab. With the editor alone, the menu moves left of the minimap and scrollbar (`EditorView::right_columns_w`, new).
  - **Rendering** follows the text: `EditorArea::sync_previews` renders again when the buffer's version changed, only while the preview shows; D-307 keeps a chunk's unchanged blocks, so typing re-shapes only the paragraph edited.
  - **Headings by level:** `DocPopup::document()` sizes headings as a rendered page does (H1 11 px larger than body text, H2 7, H3 4, H4 2, H5 1, H6 body size); popups and chat keep every heading one size up. `Block::Text::heading` is now the level (0 for none).
- **Verified:** tests (a previewed file opening beside its preview and a plain file opening alone; the editor staying the document's widget; rendered at once and again after an edit; Preview alone and Editor alone through the menu's request; no re-render while hidden; the host removed on close; headings by level in a document and not in place); snapshots of a temporary copy of `axum-service`'s README with headings, a list, inline code, bold and italic: Editor and Preview, the menu open with the three views, Preview alone, Editor alone with the menu clear of the minimap. fmt, clippy, all tests, the kit verifier.
- **Not done:** block quotes, images and task lists render as plain paragraphs (the doc renderer doesn't draw them); the preview doesn't scroll with the editor; links in it don't open; code blocks aren't syntax-coloured there; the view chosen isn't remembered per file.

### D-317 · The branch widget as OpenIDEA's: its state, markers and tooltip (user)
- **What (Chris: improve the title bar's branch selector, "I want *exactly*" OpenIDEA's; its implementation read for this, `src/features/vcs/BranchWidget.tsx` and what it uses, OpenIDEA being Apache-2.0):** the work comes in steps; this is the first, the widget and the branch data under it. The popup, its submenus and operations, and the incoming/outgoing commits follow.
  - **Data (`oxide_git::refs`):** one `git for-each-ref` reads every local and remote branch with its upstream, ahead and behind counts, commit and time, and the tags (`origin/HEAD` left out). gix says whether an operation stopped part way (rebase, merge, cherry-pick, revert, `git am`; bisect ignored), and during a rebase `rebase-merge/head-name` gives the branch (HEAD is detached then). `Branches` gains `refs`, `tags`, `head_commit`, `operation` and `rebasing`, with `current_ref` and `head_label` (the branch, else 8 characters of a detached commit, else "No commits").
  - **The widget (`branch_widget.rs`, rewritten to OpenIDEA's `.widget`):** 30 px tall (26 compact), 8 px padding, 4 px gaps, 6 px radius, at most 280 px wide (the name cut to fit); a 16 px icon, the branch's (a commit's when detached) muted; the name, or the operation's title ("Rebasing main", "Merging", "Applying patches to main"…); the 12 px incoming then outgoing markers (IntelliJ's `changesUpdate`/`changesPush`, their own blue and green) when behind or ahead; a 14 px chevron, faint. Hover `#ffffff17`, pressed `#ffffff29`. Icons are faded to OpenIDEA's colours (the renderer has no tint: #CED0D6 at 0.6 is its muted, 0.32 its faint).
  - **Tooltip:** OpenIDEA's lines ("Git branch: main" or "… (rebase)", "Tracking origin/main", "1 incoming, 2 outgoing commits"), one a line as IntelliJ shows them (OpenIDEA's run together on one line, a CSS slip). Over a marker, its own count. The kit's `Tooltip` now draws several lines (`\n`); it had shaped the text as one line, so a second line was cut off.
  - **Clicks:** the widget opens the branches popup; a click on the markers will open the incoming and outgoing commits (a later step; for now it opens the popup too).
  - New icons from IntelliJ's expui and OpenIDEA's own (`icons/README.md`).
- **Verified:** tests (`for-each-ref` on a real clone one commit ahead and behind, with a tag and a `feat/x` branch; a rebase stopped on a conflict read as an operation on `main`; the widget's text, markers and tooltip for a branch, a detached commit, a rebase and an empty repository); a snapshot of a clone ahead and behind: the icon, `main`, both markers, the chevron, the hover fill and the three-line tooltip. fmt, clippy, all tests.

### D-318 · The Branches popup as OpenIDEA's (user)
- **What (D-317's second step):** the title bar's branch widget opens OpenIDEA's Branches popup (`branches/`), replacing the flat list (New Branch…, then names) of D-156.
  - **Model (`branches::model`, pure and tested):** OpenIDEA's `buildBranchRows`: an operation's rows (Resolve Conflicts…, Continue/Skip/Abort Rebase, Abort Merge, …), the sync actions (Update Project… ⌘T, Commit… ⌘K, Push… ⇧⌘K, Incoming and Outgoing Commits…), New Branch… (⌥⌘N) and Checkout Tag or Revision…, then Recent (at most 5), Local, Remote and Tags (newest version first). Lists put the current branch, then favorites, then the rest; names split into folders at `/` (Group by Prefix), pinned leaves before folders before the rest at each level. Default expansion as OpenIDEA's (Recent open; Local open without recents; Remote and Tags closed; remotes' top folders, Recent's folders and the current branch's folder open). Searching (`word_match`: a substring, else each character at a word start or continuing): every group open, Recent and action separators dropped, only matches, the matched characters lit, and the best row selected (`preferred`: actions, then recent, local, remote, tags; within a kind the match nearest the last segment's start). Per-branch submenus (`menu`) item for item as OpenIDEA's for the current branch, other local branches, remote branches and tags. What's remembered (`Memory`, in the workspace state): favorites (`main`/`master` until edited), recent branches (20 kept), the options and expansion.
  - **Widgets (`branches::popup`):** a 380 px box (OpenIDEA's surface: `#26282c`, `#33353b` border, 10 px radius, its shadow); the search row (a bare `SearchField` "Search branches and actions", Fetch, Options with Group by Prefix, Show Recent Branches, Show Tags); the list, 4 px in, at most 440 px, scrolling: rows 24 px (22 compact) 6 px from the sides, hover selecting, the active one `#2a4371`; action rows with their icon and shortcut; group and folder rows with chevrons; branch rows with the current-branch mark or a star (filled for favorites, an outline on hover, clicked to toggle), the name, a "current" badge, incoming and outgoing counts, the upstream and a chevron; tag rows. Keys stay in the field: ↑/↓ wrap, PageUp/PageDown, Enter, → at the text's end opens a branch's submenu or a group, ← at its start closes a group, Escape closes. A branch's submenu (`ContextMenu`, now with red `danger` rows) opens beside the popup at its row.
  - **Kit:** `SearchField::bare()` (no frame) and `pass_through` (an owner takes keys given the caret's place); `MenuRow::danger()`.
  - **Wired now:** Checkout (local or remote; recents recorded), the favorite star and item, Update Project, Commit, Push, Fetch, Resolve Conflicts, New Branch (the old prompt). The rest of the submenus' operations and dialogs, the operation rows and Incoming and Outgoing Commits come next (they say "not yet" until then).
- **Verified:** model tests (the rows in OpenIDEA's order with pinning, folders and default expansion; recents and an operation's rows; filtering, highlights and the preferred row; word matching; favorites and the memory round trip; the four submenus item for item, and detached HEAD); a popup test through the key path (the first action selected and the field focused, ↑ wrapping, typing selecting the branch, → opening its submenu, its choice coming back as Checkout with the popup closed, Enter running an action, Escape closing); snapshots on a clone ahead and behind with `feat/login` and `feat/ui/menu`: the popup as OpenIDEA's, "lo" filtering to `feat/login` lit, → opening its submenu. fmt, clippy, all tests.
- **Not yet:** resizing the popup (its size is remembered but there are no grab edges); the native-title tooltips on rows.

### D-319 · The Branches popup's operations and dialogs (user)
- **What (D-317's third step):** the popup's actions and every branch's and tag's submenu item now do what OpenIDEA's do.
  - **`oxide_git::branch_ops`** (git CLI, off the UI thread): checkout as OpenIDEA's (a local branch; a remote one as a new tracking branch, or the local one reset to it when it isn't ahead, else "ahead" or "tracks something else" reported; a tag or revision detached; files git would overwrite reported; Smart Checkout stashing around it; Force discarding); new branch from `HEAD` or a ref (`switch -c`/`branch`, overwrite, `--no-track` from a remote branch of another name); rebase onto and merge (by `refs/heads/`/`refs/remotes/` so a tag of the same name isn't taken), checkout and rebase, pull a remote branch with rebase or merge, each with local changes stashed around it (left stashed if it stops on conflicts); update a non-current branch (fetch, then fast-forward only); rename (upstream unset if asked); delete (`-d`, else `-D` when not fully merged, its tip returned); delete a remote branch; push a branch, push and delete tags; continue, skip and abort an operation; the commits between two refs.
  - **Dialogs (`branches::dialogs`, declarative in the kit's `Dialog`):** Create New Branch (from `HEAD`: the current name, which exists, so Create starts off; from a remote ref: its local name; from a branch or tag: `name-copy`), Rename Branch, Checkout Tag or Revision. The name is cleaned as it's typed (IntelliJ's `cleanUpBranchNameOnTyping`: spaces to `-`, git's forbidden characters dropped…), checked as `git check-ref-format` would (OpenIDEA's messages, in red), OK enabled only while it's right; Checkout branch, Overwrite existing branch (when the name exists) and Unset upstream branch (when it has one) as checkboxes; local folders matching what's typed listed under the field.
  - **Questions:** Git Checkout Problem (Smart Checkout, Force Checkout, Don't Checkout, with the files), Checkout of a remote branch whose local one is ahead (Rebase onto Remote, Drop Local Commits), Delete Remote Branch; a local branch tracking another becomes Create New Branch from the remote one.
  - **Kit:** `Dialog::show_with` (a form between the message and the buttons; Enter presses the default button while it's enabled, `set_default_enabled`); `ContextMenu::show_from_list` (the first row highlighted, ← closes it), so → then Enter checks out.
  - **Also:** Show History opens the Git window with its Branch filter set (`Log::show_branch`); recents are recorded on checkout and new branches; the operation rows run continue/skip/abort.
- **Interim, not OpenIDEA's yet:** Compare with… and Incoming and Outgoing Commits (also the widget's markers) show the commits in a plain dialog rather than OpenIDEA's Compare window and Sync Commits popup; Show Diff with Working Tree says it isn't there yet; notifications have no Restore or View Commits actions; Push of another branch pushes to the first remote rather than opening a Push dialog; folder suggestions are listed, not chosen with ↑/↓.
- **Verified:** `branch_ops` tests on real clones (a remote branch checked out as a tracking branch, then reported ahead after a local commit; a tag detached; branches made from `HEAD` and from a remote branch without tracking, renamed, deleted merged and forced with the tip returned; a merge with an uncommitted change kept around it; the commits between refs); name checks and cleaning; the dialogs (Create off for an existing name, a typed name cleaned, Enter answering; Rename refusing an unchanged name; Escape); snapshots on a clone: "new" then Enter opening Create New Branch, "my new  thing" typed as `my-new-thing`, Enter creating and checking it out (`git branch`); "main", →, Enter checking it out from the submenu, the popup then showing it under Recent; the markers opening the incoming and outgoing commits. fmt, clippy, all tests.

### D-320 · Sync Commits, Compare and Show Diff with Working Tree as OpenIDEA's (user)
- **What (D-317's fourth step, replacing D-319's interim dialogs):** OpenIDEA's Sync Commits popup (`branches::commits`), also used for Compare with… and Show Diff with Working Tree: under the branch widget, 560 px (Compare 640), its surface; a bold header ("Incoming commits", "Outgoing commits", "Incoming and outgoing commits", "Compare main with feat/x", "Difference between feat/x and the working tree"); 22 px rows at most 320 px: sections (the direction's arrow, its title, the count at the right, mono 11 px) when both directions have commits (Compare: always); commits as the short hash (mono, muted), the subject (whitespace collapsed, cut at 72 characters with "…"), the author and the time (`Today 20:59`); files as their status letter (coloured) and path; empty states ("Up to date with origin/main", "This branch has no upstream. Push it to compare with a remote branch.", "No differences"); a footer with Open in Git Log. ↑/↓ move (wrapping, past sections), Enter or a double-click chooses, Escape closes.
  - **Where from:** the widget's markers and Incoming and Outgoing Commits… (the current branch against its upstream: `branch..upstream`, `upstream..branch`); a submenu's Compare with… (`HEAD..ref`, `ref..HEAD`); Show Diff with Working Tree (`git diff --name-status ref`).
  - **What a choice does:** a commit (or Open in Git Log with one selected) is selected in the Git window, which opens; a file opens the diff viewer of the ref's version (read-only) against yours.
  - **Git (`cli::log_range`, `cli::diff_files`),** read off the UI thread (`Git::spawn`, `Done::List`).
- **Verified:** a test (sections not selectable, ↓ wrapping past them, Enter choosing and closing, Escape closing an empty one); snapshots on a clone one ahead and behind: the markers opening the popup with both sections, each commit's hash, subject, author and time, and the footer; Show Diff with Working Tree from `feat/login`'s submenu listing README.md, Enter opening its diff (`feat/login (Read-only)` against yours). fmt, clippy, all tests.
- **Still not OpenIDEA's:** Compare has no "Show Diff" of the whole tree (there's no multi-file diff view); notifications have no Restore, View Commits or Delete Tracked Branch actions; the Branches popup doesn't resize; branch rows have no tooltip of the full name.

### D-321 · A skeleton while a conversation loads (user)
- **What (Chris: "add some skeleton views whilst we are waiting for a conversation to load in AI Agent view"):** reopening a remembered session left the transcript blank under the header while the agent started and replayed it (`session/load`), then streamed the old messages in one by one. Now `agents::log::Skeleton` stands in the transcript's place for as long as the chat is `loading`: grey bars laid out as the log is (its centred column, at most 960 px, the same padding, lined up with the composer): "You" over a bubble with two lines at the right, then the agent's name, three lines, a folded step's line and two more, repeated as far down as there's room with the widths varied so it doesn't look stamped. The bars are the log's rule colour (`#393b40`) and the bubbles its bubble colour, pulsing from full to half strength and back every 1.6 s (eased).
  - **The replay stays hidden until the load answers,** then shows whole (the scroll view following its end), rather than rows appearing under the skeleton.
  - **No OpenIDEA counterpart:** its session view has no skeleton, so this follows the log's own look rather than a port.
  - **Energy:** it redraws its own bounds 30 times a second only while shown (as the working line's shimmer); hidden, it draws nothing and schedules nothing.
- **Verified:** a test with a stand-in agent that can load sessions (a remembered session reopened: the skeleton shown and the transcript hidden, still so while the replay arrives, then the transcript shown and the skeleton hidden once the load answers); a snapshot of the app with a stand-in `claude-agent-acp` on `PATH` that never finishes loading: the skeleton under the header, in the log's column above the composer, the tab spinning. fmt, clippy, all tests.

### D-322 · Agents' questions as OpenIDEA's question card, agents encouraged to ask; the prompt says it queues (user)
- **What (Chris: "changing the placeholder text in the agent composer view to reflect that you can queue messages whilst work is going on… copy OpenIDEA's tool for asking questions, and encourage agents to use it"):**
  - **Placeholder:** while the agent works the prompt reads "Queue a follow-up: it's sent when the agent is done", back to "Describe a task, use / for commands" after (`EditorView::set_placeholder`).
  - **OpenIDEA has no question tool of its own** (read for this): it shows each agent's built-in question tool (Claude Code's AskUserQuestion, Codex's, Qwen's, Copilot's) in one card above the composer. It adds no prompt text to encourage it.
  - **How questions reach OxIDE:** the Claude Code adapter OxIDE runs (`@agentclientprotocol/claude-agent-acp` 0.112, read for this) puts AskUserQuestion to the client as an ACP **form elicitation** (`elicitation/create`, `mode: "form"`: a field `question_N` per question, a string with `oneOf` options or an array with `anyOf` ones, and `question_N_custom` its "Other"), and **turns the tool off when the client doesn't offer forms**: until now Claude couldn't ask OxIDE's user anything. `oxide-acp` now offers `elicitation.form`, decodes the form (`elicit_fields`; fields ordered by key with numbers compared as numbers, since `serde_json` sorts keys here: an agent's own order is lost for other forms), handles `$/cancel_request` (`AcpEvent::Withdrawn`) and answers `accept` with the content, `decline` (Skip: the model is told the user skipped) or `cancel` (the turn stopped).
  - **The card (`agents/question.rs`), OpenIDEA's look:** 12 px padding, `#212326` on a `#40434a` border, 4 px corners, 8 px above the composer; tabs for several questions (OpenIDEA's compact tabs, answered ones checked); the question (its header as a tag when there's one question); options as cards (`#26282c` border, hovered or the keyboard's row `#2e2f30` filled with a `#40434a` border, picked with an accent border; a 16 px radio or check box; the label, "Recommended" for OpenIDEA's " (Recommended)" suffix, the description; the key number at the right); Other, its "Type your answer" field under it; Skip (flat), Previous / "1 / 2" / Next (with several), Submit (the default button, enabled once every question has an answer and no Other is empty). The body is drawn by hand (an imperative widget: radios, option cards and wrapped text aren't in `kit::view`); the field and buttons are kit widgets. As tall as its tallest question, so paging doesn't move the composer; the field is placed in room the body keeps under Other, shown only once that room is laid out (never a frame out of place), and typing doesn't move it (so it keeps the focus).
  - **Keys:** the card takes them when it appears unless you're typing a prompt; 1–9 pick (as keys or as text an input method commits), ↑↓ move the keyboard's row, Space picks it, ←→ change question, Enter picks the row until the form is complete and then submits, Escape skips; afterwards the focus goes back to the prompt.
  - **The log:** "Waiting for your answer: …" while it waits (a turn holding one stays open), then OpenIDEA's line: the answers (", " within a question, "; " between) or "Skipped" or "Cancelled", then the question; the working line says "Waiting for your answer…" (OpenIDEA's). One card at a time, oldest first; a stopped turn or the agent leaving cancels what's waiting.
  - **Encouraging agents (new; OpenIDEA doesn't):** Settings ▸ Tools ▸ AI Agents ▸ Encourage agents to ask questions (`agents.ask_questions`, on by default) appends an instruction (`agents::ASK_QUESTIONS`) to the system prompt of agents that take one (ACP's `systemPrompt`, append mode, sent on `session/new`, `load` and `fork` only when the agent advertises `sessionCapabilities.systemPrompt`; the Claude adapter appends it to Claude Code's own prompt): ask rather than guess when a decision is the user's (ambiguous requests, real trade-offs, hard-to-undo steps), two to four options with one recommended, not about what it can find out itself. Worded without naming any agent or tool (D-070). Applies to sessions started after a change.
- **Verified:** `oxide-acp` tests (the adapter's form decoded in order, options, the multi-select, a boolean; `$/cancel_request`); the card's model (a form to questions and Other; picks, a radio's alone; Other's text; the content as the adapter reads it back; the summary; one question taking the message; a typed and a yes/no field); a card test (Other's field hidden until the body made room, then shown inside it and focused, typing kept there and focused, Previous and Next only where there's a page); an end-to-end test with a stand-in agent (the instruction in `session/new`'s `systemPrompt`; the card shown with the keys on it; Enter, Enter answering `accept` with `{"question_0":"List"}`; the log's line; the focus back on the prompt; next time Escape answering `decline`, "Skipped"); the placeholder while a turn runs; snapshots of the app with a stand-in `claude-agent-acp` sending a two-question form as the adapter does: the card with tabs, descriptions, Recommended and keys; picking by digit; the multi-select with Other's field under it, typed into; Submit sending `{"question_0":"In memory","question_1":["PATCH /todos/:id","GET /todos?done=true"],"question_1_custom":"Bulk import"}`; the card gone and the prompt back to its usual placeholder. fmt, clippy, all tests.
- **Not verified:** with the real Claude Code (it would use Chris's sign-in); that Claude asks more often with the instruction. **Not done:** OpenIDEA's option previews (`_claude/askUserQuestionOption`), a "needs input" mark on the tab and a notification while a question waits, and other agents' own question formats (Qwen's `_meta.qwenQuestions` permission requests).

### D-323 · A plan reviewed in a card: Request changes, Accept, Accept and use auto mode (user)
- **What (Chris: "a similar skill for plan… when an agent returns a plan, display that in a nice widget, giving options to do things like request changes, accept, and accept and turn on auto mode"):**
  - **How a plan arrives (the Claude Code adapter 0.112, read for this):** in plan mode Claude ends with ExitPlanMode, which the adapter reports as a tool call titled "Approve Plan" of ACP's `switch_mode` kind with the plan as its text content, then asks with `session/request_permission` ("Ready to code?") offering "Yes, and use auto mode" (`exit-plan-auto`; "bypass permissions" too if the session began so), "Yes, manually approve edits" (`exit-plan-default`, `allow_once`) and "No, keep planning" (`reject`), and to some clients "Yes, clear context and …". Accepting switches the session's mode (the adapter sends the new mode, which the mode picker shows). "Keep planning" stops the turn; a permission answer carries no text.
  - **Recognised without naming any agent (D-070):** a permission request whose tool call is `switch_mode` and carries text (its content, else a `plan` in its input; `plan::plan_text`, merging the request's view of the call over the log's) is a plan. Other permission requests stay as they were.
  - **The card (`agents/plan.rs`),** the question card's look (D-322) in the same slot above the composer, after any question: a "Plan" header with the agent's question; the plan as a document (`DocPopup::document`: headings by level, lists, code) on a darker panel, scrolling past 360 px; then Request changes (flat), and the agent's accept options as buttons in reverse so its preferred (first) one is last and the default button. Their names are made plain (`accept_label`): the `allow_once` one is "Accept", "Yes, and X" is "Accept and X", "Yes, X" is "Accept, X", anything else as the agent wrote it.
  - **Request changes** opens a field ("What should change?…"); the button becomes Send changes, Enter sends, Escape closes it, and accepting is off meanwhile (it would drop what's typed). Sending answers the reject option and puts what you typed first in the chat's queue, so it goes as the next prompt as soon as the stopped turn ends: the agent plans again with it. Empty, it just keeps planning.
  - **Keys and focus:** the preferred accept button takes the focus when the card appears (Enter accepts) unless you're typing a prompt; afterwards the focus goes back to the prompt.
  - **The log:** a plan's permission line reads "Waiting for you to review the plan", then "Plan: Accept and use auto mode" / "Plan: Changes requested" / "Plan: Cancelled"; the working line says "Waiting for your review…"; the plan itself stays in the log in its "Approve Plan" step. A stopped turn, the agent leaving or a withdrawn request (`$/cancel_request`, now also for permission requests) closes the card.
- **Verified:** tests (plans recognised from content or input and not from other kinds; the labels; the card: the default button last and accepting with its option on Enter, Request changes opening the field focused, Escape closing it, typing and Enter answering the reject option with the text); end to end with a stand-in agent sending the adapter's tool call and request (the card shown; Request changes with "Use Postgres instead" answering `reject`, the turn ending `cancelled` and the feedback sent as the next prompt; the next plan's card focused on its default button, Enter answering `exit-plan-auto`; the log's lines); snapshots of the app with a stand-in `claude-agent-acp` in plan mode: the card with a realistic Markdown plan, the three buttons, the log and working line waiting; Request changes open with feedback typed, Send changes, the accept buttons off. fmt, clippy, all tests.
- **Not verified:** with the real Claude Code in plan mode. **Not done:** OpenIDEA has no such view, so nothing was ported; no "Open in editor" for long plans; the adapter's clear-context options are shown as buttons like the others (labels can be long).

### D-324 · Settings as a window of its own, in OpenIDEA's layout (user)
- **What (Chris: "a true window with traffic lights (maximise disabled)" and "much more closely follow the layout and style of OpenIDEA's"; asked, he chose OpenIDEA's per-page "Global | This project" switch over the per-setting "For this project only" box, and the IDE usable while it's open):** OpenIDEA's Settings (`src/features/settings/*`, `src-tauri/src/windows.rs`, read for this) ported; it opens a native window 980 × 720 (min 900 × 700), its 40 px title bar over the content, the zoom button working (Chris wants it off here).
- **Kit (`oxide-ui`):**
  - `WindowSpec::style`: `WindowStyle::Popup` (as before) or `Titled { title_bar, maximizable }`. The host keeps the system's frame for a titled window (macOS: transparent full-size-content title bar, title hidden), `with_enabled_buttons(CLOSE | MINIMIZE)` when not maximizable (the green button greyed), an opaque surface, no shadow from its pixels, and no `configure_popup`.
  - The traffic lights are laid out as the main window's (the JBR layout, D-190) at the window's title bar height: `platform::title_bar` kept its constraints in one list, so a second window would have undone the main window's; now one per `NSWindow`, dropped on close (`forget_title_bar`).
  - **A bug fixed on the way:** declarative views in a secondary window never re-rendered (or re-rendered into the wrong tree). `view::flush` took every tree's dirty components and looked their widgets up in the tree it was given; ids are per tree. Each tree now has a `uid`; a component records its tree; a flush renders only its own (test: `views_rerender_in_their_own_tree`).
- **The window (`settings_dialog.rs`, rewritten around the same draft and outcomes):**
  - OpenIDEA's colours throughout (`#191a1c` ground, `#26282c` lines, `#40434a` frames, `#2a4371` selection, `#71a1fe` links).
  - **The header:** "Settings", 13 px semibold, after the traffic lights; the rest moves the window.
  - **A split** with the sidebar at 22.5 % (160 px to 40 %, remembered).
  - **The search:** OpenIDEA's every-word match over a page's path, titles, help and sections; ↑↓ from the field move the tree. Escape clears a search, then cancels.
  - **The tree:** chevrons, 20 px levels, bold top groups, edited pages blue, a full-width selection, the keys above, matches lit.
  - **The page header:** breadcrumb, Reset, scope, Back/Forward.
  - **Sections:** `SettingDef::section`, assigned to the platform's, the Rust language's and the agents' settings.
  - **Rows:** "Label:" in a column sized to the section's labels (estimated from their length at 13 px: the declarative layer has no grid), controls OpenIDEA's widths, help wrapped (`Help`), found rows tinted.
  - **Group pages:** a description and links.
  - **Footer:** Edit settings.toml as a link, then Cancel · Apply · OK (Apply only with pending edits).
  - **Keys:** ⌘W and the close button cancel; ⌘W used to reach the workbench and close an editor tab behind a secondary window, and the window's root now takes it. ⌘, in it is swallowed.
  - Window frames are saved per key, so Find in Files' and Settings' no longer overwrite each other.
  - **Scope:** a page with per-project settings shows the switch (while a project is open). This project shows only those settings (they'd be disabled in OpenIDEA; the declarative checkbox and fields have no disabled state yet), and a note says where edits are saved. It replaces each row's "For this project only".
  - Run/Debug Configurations and View Breakpoints keep their modal overlay (`Scrim`).
- **Not OpenIDEA's (yet):**
  - matches aren't lit inside the page's labels, only their rows tinted;
  - number fields show an error label rather than a red frame;
  - there's no status line for a failed save;
  - the label column is estimated, not measured.
- **Verified:**
  - tests: the tree in order and closed, opening, searching with every word, lit labels, the page a search picks (not a group shown only for its pages); sections and group descriptions; the window opened titled and not maximizable, the scope switch only where a project may override, Apply and Reset and the blue page with an edit, Escape clearing a search then cancelling, ⌘W cancelling, the close button cancelling; views re-rendering in their own tree;
  - snapshots of a temporary copy of `axum-service`: Appearance (sections, checkboxes, wrapped help), a search for "sticky" landing on Editor › General with its rows tinted and a field, "wrap" with a long help wrapped in the column, the Editor group page, Git with the switch and its note, the Keymap page;
  - fmt, clippy, all tests, `kit-spike` and `ui-spike --verify-partial` (all binaries rebuilt).
- **Not verified:** the native traffic lights (headless snapshots don't draw them; the screen was in use, so no live capture): their centring in the 40 px header and the greyed zoom button.

### D-325 · The plan card's document with rounded edges (user)
- **What (Chris: "add rounded edges to the scrollable content in the plan skill view"):** the plan's scrolling area in the plan card (D-323) is an island (`Panel::island`, 8 px, on the card's `#212326`) instead of a 4 px rounded background: its corners are drawn over what scrolls, so the plan is clipped to the rounded shape, and `scroll_rect` repaints them after a blit (D-108), so scrolling never carries a corner along.
- **Verified:** a snapshot with a stand-in agent sending a plan taller than the card's 360 px: the four corners rounded, the last line clipped by the shape. fmt, clippy, all tests, `kit-spike --verify-partial` (islands under scrolling are its D-108 case).

### D-326 · A Notifications tool window, at the top right (user)
- **What (Chris: "create a notification tool window at top right"):** OpenIDEA's Notifications window (`src/workbench/Notifications.tsx`, `notificationStore.ts`, read for this), first on the right stripe (OpenIDEA's order 0). OxIDE had only the status bar's notice, gone at the next action, set from 88 places; rather than change each, `Notifications::observe` keeps each new notice the status bar shows, so everything the IDE reports lands in the window.
  - **Model:** newest first, at most 200 (OpenIDEA's), in memory while the IDE is open (as OpenIDEA's). Level from the words: "failed", "Can't", "error", "not found"… an error; "conflict", "warning", "not yet"… a warning; else info. Title and text: the first line and the rest; a long first line split after a short lead ("Pull failed: There is no tracking…" is "Pull failed" over the rest).
  - **The window:** IntelliJ's bell (expui `toolwindows/notifications`, 20×20); rows as OpenIDEA's list (padding 14/34/14/14, the level's 16 px icon, the title 13 px semibold `#dfe1e5` with the time "HH:mm" in 12 px `#73767c` after it, the text `#9fa2a8` wrapped, × always shown at the top right, hairlines `#26282c` between rows); "No notifications" when empty; Clear All (the delete icon) among its header controls. Showing it marks all read.
  - **The badge** (`StripeButton::set_badge`, new): the unread count in OpenIDEA's pill (13 px tall, `#40434a`, 9 px semibold `#d1d3d9`), 10 px in from the icon's left and above it, on a layer of its own so it draws over the icon.
- **Not done (OpenIDEA has them):** balloons (bottom right, fading after 10 s, errors sticky), action links on notifications, per-group settings and Don't Show Again; the status bar keeps showing the notice as before.
- **Verified:** a test (a notice kept once while it shows and again when it comes back; levels; title and text split; read, remove, the 200 cap, clear; the clock); snapshots of a temporary repository with no remote: Fetch and Pull, the bell badged "2" (zoomed: the pill over the bell), then the window: "Pull failed" (error icon) over git's message and "Fetch: done" (info), times, × on each, the badge gone. fmt, clippy, all tests, `kit-spike --verify-partial`.

### D-327 · The title bar's gear, as OpenIDEA's (user)
- **What (Chris: "create the gear icon button at top right of window. Check OpenIDEA's implementation to understand its purpose and details"):** OpenIDEA's `GearButton` (`src/workbench/TitleBar.tsx`, read for this) is IntelliJ's main toolbar gear, "IDE and Project Settings": the title bar's last item, 12 px after the toolbar's, a 30 px square button (26 compact; 6 px corners), the settings icon in `--fg-secondary`, toolbar hover and pressed fills, looking hovered while its menu is open. Its menu: Run Anything; Settings…, Plugins…; Theme ▸ (the themes, Appearance…); Keymap ▸ (the keymaps, Configure Keymap…); View Mode ▸ (Zen, Full Screen); Customize Main Toolbar ▸; Check for Updates.
- **OxIDE's (`gear.rs`):** the same button at the title bar's right end, the run widget moved left of it. **Lined up with the right stripe's icons** (Chris, after: "make sure that the gear icon aligns with the right rail icons"): sized and placed as the stripe buttons' highlight (`stripe_button` less `stripe_inset`, mirrored: 30 px and 5 px from the edge, 24 and 5 compact), with their corner radius, so its centre is theirs (checked zoomed in, over the bell). Its menu keeps OpenIDEA's order with what OxIDE has: Settings… (⌘,); Theme ▸ Dark (checked: the only theme) and Appearance… (Settings on Appearance); Keymap ▸ macOS (checked: the only keymap) and Configure Keymap… (Settings on the Keymap page); View Mode ▸ Full Screen (⌃⌘F, the window's own full screen; `WidgetTree::native_window`, new). Left out, with nothing behind them yet: Run Anything, Plugins…, Zen, Customize Main Toolbar, Check for Updates. The menu opens under the gear, its right edge with the gear's; a click on the gear again closes it.
- **Verified:** a test (a click opens the menu and marks the gear open, another closes it, Configure Keymap… opens Settings on its Keymap page); snapshots: the gear at the right end with its tooltip and the run widget left of it, the menu, the Keymap submenu (opening left, no room right), Configure Keymap… opening the Settings window on Keymap. fmt, clippy, all tests, `kit-spike --verify-partial`.

### D-328 · CSS, SCSS, JSON, TOML and YAML (user)
- **What (Chris: "add some more language support. CSS, SCSS, JSON, TOML, YAML. Starting small with those, because they don't require deep tooling. Later we will progress to Swift, Kotlin, Typescript and Javascript"):** four language crates (ADR 0006), like Markdown, with no profile and no tooling: **`oxide-lang-css`** (CSS and SCSS together: one family, shared queries and icons), **`oxide-lang-json`**, **`oxide-lang-toml`**, **`oxide-lang-yaml`**.
  - **Grammars** (MIT, C, each in its language crate per D-072): `tree-sitter-css` 0.25, `tree-sitter-scss` 1.0 (built against the runtime directly; resolves to the workspace's tree-sitter 0.27), `tree-sitter-json` 0.24, `tree-sitter-toml-ng` 0.7, `tree-sitter-yaml` 0.7. Their licences are in each crate's `queries/` (three of the published crates ship none; their MIT text is written out with the repository and authors from their metadata).
  - **Highlighting, curated:** upstream's queries are written for Neovim, where the last match wins; OxIDE takes the first. As they were, YAML keys would have been strings, TOML's `(pair (bare_key))` would have coloured whole pairs, and JSON keys strings. Rewritten specific-first, punctuation and operators left plain, IntelliJ's choices: keys as properties (purple); CSS element selectors as `tag` (Darcula's `#e8bf6a`, a new platform capture colour), classes and ids as types, at-rules as keywords, values as numbers and strings; SCSS's own patterns (`$variables`, mixins, `@include`, control words) before CSS's; TOML table names as keywords.
  - **Folds and sticky headers, symbols, comments:** as `workbench.md` lists. Symbols' labels: `oxide-syntax`'s fallback now tries a `key` field (quotes trimmed) before the node's head text, and the head text stops at the end of its first line (a TOML table's node holds its pairs; a CSS rule's first selector line), neither changing Rust's.
  - **Injection names:** `css`, `scss`/`sass`, `json`/`jsonc`, `toml`, `yaml`/`yml`, so Markdown code blocks in those are coloured.
- **Not done:** JSON Schema validation and completion, YAML's language server, SCSS's indented `.sass` syntax, `.json5`, files named rather than extended (`Cargo.lock`, `.prettierrc`): their tooling or grammars can come later. The status bar's language indicator still shows the project's profile ("Rust"), not the file's language.
- **Verified:** each grammar and its queries load; symbol tests (JSON keys and the path at a caret, YAML keys with quotes off, TOML tables by header, a CSS rule by its first selector line and an at-rule, an SCSS mixin); snapshots of a temporary project with a sample of each (CSS and SCSS rules, selectors, variables, at-rules; JSON keys, strings, numbers, literals; YAML keys, anchors, booleans, numbers, flow lists; the fixture's `Cargo.toml` with tables, keys, inline tables). fmt, clippy, all tests.

### D-329 · JSON Schema validation and YAML's language server (user)
- **What (Chris: "let's go for JSON schema validation + YAML language server support"):** the JSON and YAML languages contribute language servers (ADR 0006: a language's server is the language's, not a profile's), the ones VS Code and OpenIDEA use:
  - **JSON:** `vscode-json-language-server --stdio` from `vscode-langservers-extracted`, with `handledSchemaProtocols` file/http/https in `initializationOptions` (without it the server asks the client to fetch schemas, a request OxIDE doesn't serve) and `json.schemas` associating well-known files with SchemaStore's schemas (`www.schemastore.org`: `json.schemastore.org` redirects). A file's own `"$schema"` works too.
  - **YAML:** `yaml-language-server --stdio`, with `yaml.schemaStore` on (its catalog maps GitHub workflows, docker-compose, Kubernetes-named files and many more) and modeline `$schema` comments.
  - **Settings:** Languages & Frameworks ▸ JSON "Validate against JSON schemas" and ▸ YAML "Use SchemaStore's schemas", both on by default; off stops validation against downloaded schemas (syntax errors still show).
- **Platform changes, none naming a language:**
  - `oxide-lsp`: `ServerCommand` (program, args, env) and `LspClient::spawn_with` with separate `initializationOptions`; settings pushed once with `workspace/didChangeConfiguration` (the Node servers read them that way); `workspace/configuration` answered per section instead of the whole object for every item (`configuration_answer`: the section's key, a dotted path, else everything, as rust-analyzer expects).
  - `LanguageServer` gains `args`, `npx_package`, `init_options` and `reports_status`. `language::server_command` finds the program on PATH or the agents' program folders, else runs it through `npx --yes --package=…` (`agents::installed_or_npx`, as coding agents do). `language::repository_root` roots a server at the nearest `.git`.
  - **Readiness:** the status bar waited for rust-analyzer's `experimental/serverStatus`, which other servers never send, so JSON's stayed "Starting". A server that doesn't `report_status` is ready when initialized, and its open documents' diagnostics and tokens are pulled then. (rust-analyzer doesn't advertise the extension in its capabilities, so it has to be declared.)
- **Not done:** fetching schemas over OxIDE's own HTTP (the servers fetch them themselves); a settings page for custom schema mappings (the `json.schemas` list is fixed for now); bundling the servers (they come from PATH or npx, so the first run without them needs Node and a network); TOML's server (taplo) and CSS's (`vscode-css-language-server`, in the same package): easy follow-ups on the same fields.
- **Verified:** unit test of the per-section configuration answer; snapshots of a temporary project: a `package.json` with `"name": 1` and `"private": "yes"` shows 2 problems in the Problems window ('Incorrect type. Expected "string".', 'Expected "boolean".'), and `.github/workflows/ci.yml` with a misspelt `stepz` is flagged from SchemaStore's catalog; both servers then show ready. The JSON server came from PATH, the YAML one through npx. fmt, clippy, all tests.

### D-330 · CSS, SCSS and TOML language servers (user)
- **What (Chris: "follow ups please", after D-329 listed TOML's and CSS's servers as follow-ups):**
  - **CSS and SCSS:** `vscode-css-language-server --stdio` (npm `vscode-langservers-extracted`, as JSON's; `npx` when not installed), one server for both: syntax errors, lint warnings (unknown properties, empty rules, duplicate properties…), completion and hover with browser support, formatting. Settings ▸ Languages & Frameworks ▸ Style Sheets ▸ "Validate style sheets".
  - **TOML:** taplo (`taplo lsp stdio`), as OpenIDEA does. npm's `@taplo/cli` is built without the LSP ("the LSP is not part of this build", tried), so there's no `npx` fallback: taplo comes from `cargo install taplo-cli --features lsp` or a release, and is found on PATH, in the program folders or in the folders the server names under the home folder (`LanguageServer::home_dirs`: taplo's `~/.cargo/bin`; an app started from the Finder has a short PATH, and the platform may not name cargo). Configured under `evenBetterToml` (VS Code's Even Better TOML section, taplo's default). ▸ TOML ▸ "Validate against JSON schemas".
  - **TOML schemas listed, not from the catalog:** taplo 0.10 can't parse SchemaStore's current catalog (its own CLI fails: "data did not match any variant of untagged enum SchemaCatalog"), so the crate maps well-known files to their schemas itself as taplo associations (regexes on the URI): Cargo.toml, `.cargo/config.toml`, Makefile.toml, rust-toolchain.toml, rustfmt.toml, taplo.toml, typos.toml, cliff.toml, pyproject.toml, ruff.toml, uv.toml, fly.toml, bunfig.toml, wrangler.toml, starship.toml. A file's `#:schema` comment works for any other.
- **Platform changes (no language named):**
  - `LanguageServer::document_languages`: extensions whose documents have another `languageId` (`scss` on the CSS server), so one process serves both; `Doc` keeps its language (`Analysis::language_of`).
  - **Whole-document sync:** taplo asks for `textDocumentSync` Full; OxIDE sent only ranged changes, which such a server misreads. `LspClient::wants_full_text` / `did_change_full`. Changes before the server answers `initialize` still go incrementally (documents open then are sent whole by `didOpen`, so only an edit in that first moment is affected).
  - **Requests only for what a server offers (a bug fix):** the workbench asked every server for inlay hints, and a refusal ("Method not found") left the document without hints for its version, so it asked again on the next pass: a stream of requests for as long as such a file was active, against the idle budget (D-329's servers could have had this since yesterday wherever they lack inlay hints). `LspClient::supports(provider)` reads the kept `capabilities`; pulled diagnostics, semantic tokens, folding ranges and inlay hints are requested only when offered. From the traces of a `Cargo.toml` snapshot: before, every refusal was followed by another `inlayHint` request (17 in the first 40 lines of the trace, which was cut there); after, 5 requests over the 24 s run, none refused.
- **Not done:** an install prompt when taplo isn't found (the status shows "taplo not found"; OpenIDEA downloads its release); Less (`.less`: no grammar yet, though the server reads it); schema mappings of the user's own.
- **Verified:** unit tests (one server telling CSS from SCSS, full-sync capability in both forms, capability values); snapshots of a temporary project: `style.css` shows "Unknown property: 'colr'" and "Do not use empty rulesets", `theme.scss` "Unknown property: 'colour'" (sent as `scss`), `Cargo.toml` with `name = 1` "1 is not of type "string"" from SchemaStore's Cargo schema; typing `zz` before `[package]` sends the whole text and taplo answers 'expected "="'. All servers show ready. fmt, clippy, all tests.

### D-331 · Swift, phase 1: the language and its toolchains (user)
- **What (Chris: "Let's do Swiftlang… support for the swift language, be allowed to select version in settings, full highlighting, SPM support in the profile, and… Preview macros with a panel encapsulated in process simulator"):** a six-phase plan (Chris chose: macOS previews first, then the iOS Simulator; interactive previews rebuilt on save; SwiftPM **and** Xcode projects; every toolchain found). This is phase 1, **`oxide-lang-swift`**:
  - **Grammar:** `tree-sitter-swift` 0.7.4 (MIT, C, alex-pinkus; the grammar OpenIDEA uses too, for outline only). Highlights curated from upstream's Neovim query (last match wins there, first here) to IntelliJ/AppCode's choices: attributes and property wrappers (`@MainActor`, `@State`) as annotations, macros (`#Preview`) as macros, capitalised calls (`Text(…)`, `VStack {…}`) as types, members and `.leading` as properties, argument labels as labels, interpolation delimiters as keywords. Tested span by span.
  - **Structure:** two `oxide-syntax` additions, both generic. `Grammar::with_kind_fields`: one node kind covering several symbol kinds (Swift's `class_declaration` is a struct, class, enum, extension or actor by its `declaration_kind`), so each gets its icon (IntelliJ's expui `nodes/` icons: `record` for structs, `interface` for protocols, intellij-rust's `impl` for extensions). `Grammar::with_locals`: property declarations and macro uses are symbols only outside function bodies, closures and statements, so Structure lists `count`, `title`, `body`, `bump()` but not a function's `let`. Fixed on the way: finding a symbol by its start byte used the empty range there, which can land in a node ending there (a doc comment above an attributed type), so its members came back empty; it now looks at its first byte.
  - **sourcekit-lsp** (rooted at the outermost `Package.swift`, else a `buildServer.json`/`compile_commands.json`/Xcode project, else the repository) and **lldb-dap**, both from the chosen toolchain.
  - **Toolchains** (`toolchains.rs`, file system only, as language crates must): Xcodes in `/Applications` (version from `version.plist`, xcode-select's marked through `/var/db/xcode_select_link`), `.xctoolchain` bundles in the two Toolchains folders (`Info.plist` names; swiftly's names derived from folder names so `.swift-version` and swiftly's `inUse` match), swiftly's folders on Linux. On this Mac: Xcode 27.2 (xcode-select), Swift 6.2.3 (swiftly's), two snapshots.
  - **The setting** `swift.toolchain`, per project. **Automatic** = swiftly's proxy when the project has a `.swift-version` (the proxy reads it), else the PATH's (`/usr/bin`'s shims: the selected Xcode), else swiftly's, else xcode-select's; or a toolchain picked by name. Automatic rather than "always swiftly's inUse", because Chris's shell runs `/usr/bin/swift` (Xcode 27.2's Swift 6.4.2) although swiftly's in-use is 6.2.3: OxIDE should build with what the terminal does unless the project says otherwise.
- **Platform changes (no language named):**
  - `SettingDef::choice_with` / `Kind::Computed`: a choice whose options are found when its page is shown; any value kept, a missing one shown as "⚠ Not found: …".
  - `LanguageServer::program_for`: the program for a server's root (a project's toolchain), since settings alone can't see the project's files.
  - The server's name before it reports one is its program's file name, not a toolchain path.
  - `profile_boundary.rs` forbids `swift`, `sourcekit`, `xcodebuild` and `simctl` in platform crates, and `xcodebuild`/`simctl` in language crates outside `run.rs` (not `"swift"`: the tool is named as its language is).
- **A bug found and fixed (all languages):** inlay hints were asked for again every frame for a file that fits on screen: hints asked through the last line were never "fresh" for a view whose range ends past it. Card.swift's trace showed 1,260 `inlayHint` requests in 40 s before, 2 after. Small files of every language had this (Rust's fixture files are mostly longer than a screen, which hid it).
- **Moved to phase 2:** runnables (`@main`, XCTest, swift-testing), which need the run configuration template to mark; the toolchain's Swift version in the status bar (Xcode's isn't in a plist; it needs `swift --version`, a tool run, so the profile's).
- **Seen, not fixed:** after picking in the Settings window, Apply and Reset light up on the next frame, which can wait for the next input.
- **Verified:** unit tests (highlights span by span, Structure and icons' kinds, locals left out, the package root, the toolchain scan on a fake tree with swiftly's config and xcode-select's link); snapshots of a temporary package: colours, inlay type hints, sourcekit-lsp's diagnostics in Problems ("Cannot convert value of type 'String' to specified type 'Int'"), the Swift page listing the toolchains; picking 6.2.3 restarts sourcekit-lsp from `swift-6.2.3-RELEASE.xctoolchain` (a swift.org toolchain doesn't have Xcode's `#Preview` macro, so sourcekit-lsp says "No macro named 'Preview'": expected); Automatic with `.swift-version` 6.2.3 runs `~/.swiftly/bin/sourcekit-lsp`, which runs 6.2.3's. fmt, clippy, all tests.

### D-332 · Swift, phase 2: SwiftPM (user)
- **What (D-331's plan, phase 2):** **`oxide-profile-swift`**, detecting `Package.swift`, and in `oxide-lang-swift` its runnables and the **Swift Package** run configuration type.
  - **Sync:** `swift --version` then `swift package describe --type json` (0.6 s on the fixture), in the Build window's Sync tab like Cargo's (D-252), at start, when `Package.swift`/`Package.resolved` change, and on demand. Resolve and Update run `swift package resolve`/`update` before it. Pins come from `Package.resolved` itself (versions 1 to 3), not `show-dependencies` (no second process).
  - **Tool window "Swift Package":** the Cargo window's pattern (filter, tree, opens), the package → Products / Targets / Dependencies. The single package opens fully the first time. Icons: IntelliJ's `library` and `plugin`, OxIDE's own cube for packages and target kinds.
  - **Runnables** from the parsed symbols (D-331's Structure) and each symbol's header: `@main` types and `main.swift`; `XCTestCase` subclasses and their argument-less `test…` methods; `@Suite` types (or any type with `@Test` functions) and `@Test` functions, named as swift-testing names them (`adds(_:to:)`, from the parameters' labels).
  - **Swift Package run configurations:** `swift <args>` with the chosen toolchain's `swift`. The toolchain setting reaches them through the language: the server's configuration (which sees settings) remembers the choice for run configurations and the sync (`tool_for`), since a configuration type sees only its values. Tests filter with `--filter '^Target\.Type/test($|/)'` (escaped: swift-testing names have parentheses).
  - **Test results:** XCTest prints `Test Case '-[Mod.Class test]' passed (0.001 seconds).` lines; swift-testing's console lines name only display names ("Test \"Casual greetings end with !\" passed"), so OxIDE asks for its **JSON event stream on standard output** (`--experimental-event-stream-output /dev/stdout --experimental-event-stream-version 0`), whose test ids are full (`GreeterTests.GreeterTests/casual()/GreeterTests.swift:9:6`). Both become `Target::Type::test` in the tree; failures carry XCTest's `error:` lines or swift-testing's `issueRecorded` messages. `SWT_SF_SYMBOLS_ENABLED=0` for test runs: swift-testing's console otherwise prints SF Symbols' private-use characters, boxes without Apple's SF fonts.
  - **Debug:** `run X` builds `--product X` and launches `<bin path>/X`; `test` builds `--build-tests` and launches `xcrun xctest [-XCTest Target.Class/test] <bundle>` (macOS). The bin path from `swift build --show-bin-path`, on the debug worker.
- **Not done:** debugging swift-testing tests (they don't run under `xctest`; its runner is SwiftPM's helper); build errors into Problems (they're links in the Run console, and sourcekit-lsp's diagnostics cover open files); the toolchain's version in the status bar (it's in the Sync tab's first step); custom target paths (`path:` in the manifest) for the ▶'s target, which is read from `Sources/<T>/`, `Tests/<T>/`.
- **Verified:** unit tests (describe and pins parsing, the window's rows and filter, runnables for XCTest, swift-testing with labels and free functions, mains, filters, both test formats, detected configurations, target location). Live on a copy of the new `fixtures/swift-package` (a library, an executable, an XCTest and a swift-testing test file, a view with two `#Preview`s for phase 4): the tool window; the ▶ on classes, suites and tests; "swift run greet" detected; the XCTest class run from its ▶ (2 of 2 passed, the gutter's results); the swift-testing suite with one test made to fail (1 failed, 1 passed, its issue as output); a breakpoint in `main.swift` hit under Debug, and one in an XCTest method hit debugging that test from its ▶. fmt, clippy, all tests.

### D-333 · Swift, phase 3: live surfaces, the preview pane (user)
- **What (D-331's plan, phase 3; ADR 0015):** the platform half of `#Preview`, naming no language.
  - **`oxide-render`: surfaces.** `scene.surface(id, bounds, opacity, radius)` and a process-wide registry of frames (`surface.rs`: a producer's `Surface` handle sets `Frame`s, each a new generation, with the rect that changed if known). The renderer keeps a texture per surface and uploads what changed since the generation it has (dirty rects merged; all of it for a new size or a gap), then draws it between the layer's quads and glyphs (`surface.wgsl`: scaled, linear, optional rounded corners, opacity; premultiplied out, sRGB in as everything else, D-009). The `rendering.md` §9 recipe, plus one bind group per surface. Rejected: frames in the colour atlas (1024², shared with emoji, cleared on overflow) and an IOSurface → Metal import (zero-copy but macOS-only and a wgpu-hal escape; measured upload is fast enough, so it's a follow-up if ever needed).
  - **Measured** (`tests/surface.rs`' ignored bench, this M-series Mac, 2400×1520 target, GPU waited): a whole 1206×2622 frame (iPhone at 3×, 12.6 MB) uploaded and drawn in a median **2.07 ms** (p95 2.61); with a 400×120 dirty rect, **0.39 ms** (p95 0.66). Within the 8.33 ms frame, and previews are usually a few hundred points at 2×.
  - **`oxide-ui`: `SurfaceView`.** The frame at its size in points, centred, smaller to fit; redraws only when told a frame arrived; input to `on_input` as `SurfaceInput` in the frame's points (mouse, scroll, keys without ⌘, input-method text, focus).
  - **`oxide-workbench`: live previews.** `LivePreviewContribution` (profiles'), `PreviewSession`, `PreviewEvent`; the Markdown preview's pane generalised (`PreviewContent::Markup | Live`): a toolbar (previews, Dark/Light, Refresh, status) over the canvas; files with previews open with it; sessions start when it shows and get the text after a save, Refresh or a 1 s pause (a timed redraw wakes it); gutter markers (the `preview` icon) beside run markers, a click opening the pane on that preview. Sessions take a plain wake function (`live_preview::Wake`), not the host's `Waker`, so tests can run them. `live_preview::test_session` makes frames for tests.
- **Verified:** unit tests (the registry's generations and dirty rects; on the GPU: 1:1 pixels, a dirty-rect update, over quads and under text, clipping, filtering, rounded corners, opacity, a dropped surface drawing nothing; the view's fit and input mapping; the pane with the test session: opens with previews, starts when shown, first frame at 2×, input, the marker's preview, Refresh, Dark/Light, closing drops the session). `kit-spike --verify-partial` has three new steps (a surface view added, one frame pixel changed, dimmed): 0 differing pixels, the pixel change repainting 1.3 %. `ui-spike --verify-partial`: 0 differing.
- **Found, not caused here:** `editor-spike --verify-partial` stops at "`*/` recolours the rows below it (0 rows)". It fails the same way at this phase's base (61ae6eb) and at D-327 (1abc7dc), before today's language work, so it's older; not investigated yet (it's a syntax-repaint check, not a pixel difference).
- **Next:** phase 4, the Swift session (D-334).

### D-334 · Swift, phase 4: SwiftUI previews on macOS (user)
- **What (D-331's plan, phase 4; ADR 0015):** the Swift profile's `PreviewSession`: a `#Preview` in a package's source shows live in the pane D-333 built, interactive, rebuilt on save, Refresh or a pause in typing.
- **The spike** (on `fixtures/swift-package`'s `GreetingCard.swift`; kept as numbers here rather than a spike crate, since its host became the product's):
  - Xcode's way isn't open: its previews pipeline and the `#Preview` macro's registry are private (`PreviewsPipeline`, `PreviewsMessagingHost`, … in Xcode's SharedFrameworks).
  - **A thunk works:** the previewed file copied into a module of its own that `@testable import`s its target (SwiftPM's debug builds are testable), so the copy's `private` views are in the same file as the preview's body; the `#Preview` blocks become plain views and exported entries, so the macro and its plugin aren't needed and swift.org toolchains preview too. The copy's types don't clash with the target's (the module's own win).
  - **An off-screen window renders and takes events:** `NSHostingView` in a borderless window at (-30000, -30000), `cacheDisplay` into a bitmap at the screen's scale (2×); `NSEvent.mouseEvent` sent with `window.sendEvent` clicks SwiftUI buttons (the fixture's toggled its `@State`). No screen recording permission, no private API.
  - **Times (this Mac, Xcode 27.2's toolchain):** `swift build --target` with nothing changed 0.87 s, after a change 1.0 s; the thunk compiled 1.8 s; the host loading it and drawing its first frame 0.41 to 0.53 s; a frame after a click 1 to 4 ms.
- **The product:** `oxide_lang_swift::previews` (finding `#Preview`s with their names, traits, statements and `@Previewable` declarations; the thunk, with `#sourceLocation` so errors give the file's own lines, the moved statements each theirs; `@main` dropped from the copy) and `oxide-profile-swift/src/preview/` (the session, the host's source). Builds on a worker, a newer one cancelling the older (killing its processes); the host built once per toolchain into the user's cache folder; the library linked against the build folder's module objects (`swift build --target` makes the target's `.o`, not a `lib<T>.a`; the package's test and executable targets are left out, from `swift package describe`); a new host per build replacing the old one, the surface keeping the last frame (dimmed) meanwhile. The host sends RGBA frames on standard output only when the pixels changed (60 Hz for 0.6 s after a command, else once a second); commands on standard input as JSON lines (load, show, dark, mouse, scroll via `CGEvent`, keys, text).
- **Measured in OxIDE:** the first preview of a package never built, 8.9 s (its first `swift build` most of it); after an edit, 1.9 to 2.4 s from the pause to the new frame; the host idle at **0.2 % CPU** (10 s sampled), sending no frames.
- **Verified** (snapshots of temporary copies of the fixture): the Card preview showing "Hello, Chris.", the private `Badge` and the button; a click on the button in the pane changing it to "Hi Chris!", "Casual", "Be polite"; typing in the `#Preview` and the pane rebuilding to show the new text; the second preview (`@Previewable @State`, `.sizeThatFitsLayout`) chosen in the picker, in Light; a syntax error showing "Line 38: expected expression…" with the last frame dimmed; a preview that crashes at run time showing "The preview stopped: …", then the Card preview chosen starting a host again. Unit tests: finding previews (names, traits, `@Previewable`), the thunk (lines kept, entries, `#sourceLocation`s), `@main` dropped, markers, deployment targets, error shortening. fmt, clippy, all tests.
- **Not done:** previews in Xcode projects (phase 5) and on the iOS Simulator (phase 6); `#Preview`s of `NSView`/`NSViewController` bodies (only SwiftUI views); traits other than `.fixedLayout` and `.sizeThatFitsLayout` (default: the view's fitting size); extensions in the previewed file on types from elsewhere in the target are copied too and can make calls ambiguous; previews of files in test or executable targets.

### D-335 · Xcode projects: folder first, an active container (user)
- **What (Chris: "I have been wondering what this will work like from an app design perspective. Most projects are very folder oriented, but Swift ones are either folder oriented (packages) or workspace/project oriented"):** ADR 0016. Chris's choices, each the recommended one:
  - **Model:** the folder is the project; its `.xcworkspace`/`.xcodeproj` is the active build context, switchable, remembered; opening a container opens its folder with it active.
  - **Project view:** files on disk by default, plus an **Xcode** view (projects, targets, their synchronized folders and groups, membership).
  - **Run:** each scheme a detected run configuration; a destination picker beside the run configuration picker, for configurations with destinations.
  - **Code intelligence:** OxIDE's own build server for sourcekit-lsp (BSP in the Swift profile), not `xcode-build-server`.
- **Why:** Chris's apps (Noise Machine, Watcher) use Xcode 16's synchronized folders, so their folders are their navigator; a folder-first model fits them and every other language, with Xcode's build model added on top.
- **Found:** a `.xcodeproj` is a folder, so `profile::project_root` would open the bundle itself as the project; fixed in phase 5.
- **Phase 5 becomes, in order:** (a) containers found, the active one, opening a container; (b) the Xcode model (`xcodebuild -list -json`, `-showBuildSettings -json`, the project file's targets and synchronized folders) and the Xcode Project view; (c) the Xcode run configuration template and the destination picker (`simctl list devices --json`); (d) the build server; (e) previews in Xcode projects. A fixture app (`fixtures/xcode-app`) to test against; Chris's own projects only read, never written.

### D-336 · Xcode projects, step 1: containers and the active one (user)
- **What (ADR 0016's step a):**
  - **`fixtures/xcode-app`:** a workspace around `Notes.xcodeproj` (written by hand in Xcode 16's format, `objectVersion = 77`, by a generator kept out of the repo): the app `Notes` and `NotesTests` on synchronized folders, the group-based framework `NotesKit` (its file listed in the project), a local package `Packages/Shared`, and a shared scheme with the tests. Signed to run locally. `xcodebuild -list` shows its schemes (Notes, NotesKit, Shared); it builds (8.2 s from nothing) and its test passes. Your own projects were only read (Watcher's project file, for the format).
  - **Containers** (`oxide-profile-swift/src/xcode.rs`): found up to three folders deep, not inside bundles, hidden folders or build output; workspaces first, then shallower, then by name; the active one the per-project setting `xcode.container` (Automatic, or a path in the folder). The profile now also detects a folder holding only an Xcode project.
  - **Opening a container:** a new profile hook, `LanguageProfile::opens_as`, answers for a tool's own project files with the folder to open and project settings to set; the app applies them over the remembered state. The `.xcodeproj` bundle no longer becomes the project root.
  - **Platform pieces (no tool named):** computed choices get the project's folder (`Options` takes `Option<&Path>`; `Settings::root`, set by the workbench); `FileTree::scan_with` lists folders matching an excluded `*.ext` as items without their contents (the Swift profile contributes `*.xcodeproj`, `*.xcworkspace`, with icons of OxIDE's own).
  - **The Swift Package window** has an Xcode section listing the containers, the active one marked; without a `Package.swift` it shows just that (no `swift package describe`).
- **Found on the way:** a stale build of `oxide-syntax` (its re-export missing) after the phase 4 commit; touching the file rebuilt it. Nothing changed in the source.
- **Not done here:** the title-bar container picker (comes with step c's destination picker); double-clicking a container in the Project view tries to open it as a text file; a global value for `xcode.container` is allowed though only a project's means much (one not found falls back to Automatic).
- **Verified:** unit tests (containers and their order on the fixture, the active one by setting and with a missing one, the choices' labels, opening a container, a file's project root, bundles as items, `opens_as` in the platform with a test profile, the window's Xcode section); snapshots: opening `Notes.xcodeproj` from the command line opens the fixture's folder with that project active (not the workspace Automatic picks), the bundles as single items with icons, the Swift ▸ Xcode settings page showing "Automatic (Notes.xcworkspace)". fmt, clippy, all tests.

### D-337 · Xcode projects, step 2: the model and the Xcode view (user)
- **What (ADR 0016's step b):**
  - **The model** (`oxide-profile-swift/src/xcode_model.rs`), read from the files, no `xcodebuild`: a parser for old-style property lists (dicts, arrays, quoted and bare strings, both comment forms); a project's navigator (groups, file references and `PBXFileSystemSynchronizedRootGroup` folders, paths resolved by source tree: `<group>`, `SOURCE_ROOT`, `<absolute>`), its targets (product type, synchronized folders and their membership exceptions for that target, the file references their build phases list), its package references (local folders, repository URLs); a workspace's projects and packages from `contents.xcworkspacedata` (`group:`, `container:`, `absolute:` locations in nested groups). Membership: a target builds a file its build phases list, or anything in its synchronized folders not excepted.
  - **The Xcode view** (`xcode_view.rs`), in the Project tool window behind a "Files ▾" switch (ADR 0016, Chris's choice): see `workbench.md`. Targets at the right only where they say something (a folder's, a group's file's, an exception).
  - **Platform (no tool named):** `Contributions::project_views` (`ProjectView`: a title and content); the app's Project tool window puts the files and each view in one panel, a flat pop-up in the header choosing which shows; `EventCx::set_hidden` so a control can do that. **The tree** stops a label short of the details column only on rows that have details: a long file name without one runs on (it was cut on every row).
- **Your projects:** Watcher's and Noise Machine's project files parse (a test reads them where present, read only); Watcher's Xcode view shows its three targets, `Models`/`Services`/`Views` and its tests' folders, opened with a state folder of its own, the working tree's status the same before and after.
- **Not done:** schemes (step c, with the run configurations); groups' and folders' build settings; editing the project file; the header's hover controls overlap the switch when the tool window is narrow; the Xcode view has no filter field (the Files view's speed search isn't there either).
- **Verified:** unit tests (the parser, the fixture's project and workspace, membership both ways, the view's rows and details, your projects parsing); snapshots of the fixture (the switch; the Xcode view: Notes with its folders and the NotesKit group, Targets with kinds, Package Dependencies with Shared local) and of Watcher; `ui-spike --verify-partial` 0 differing. fmt, clippy, all tests.

### D-338 · Xcode projects, step 3: run configurations and the destination (user)
- **What (ADR 0016's step c):** the **Xcode** run configuration type and the destination chooser (Chris's choice: scheme as the configuration, destination beside it). See `workbench.md`.
  - **Where things live:** container discovery moved from the profile to the language crate (`oxide_lang_swift::xcode`, file system only), since run configuration templates are the language's (ADR 0011); the profile tells it the active container when the setting changes (as the toolchain, D-332).
  - **Build products in OxIDE's cache**, not the project's folder and not Xcode's own DerivedData: their paths are known to the run script without asking `xcodebuild -showBuildSettings` (about a second each), and nothing appears in the project to ignore. The cost: Xcode and OxIDE don't share incremental builds.
  - **Running the app's executable directly** on My Mac (not `open`) so its standard output and error reach the Run console and Stop stops it; on a simulator, `simctl launch --console-pty`.
  - **The destination is a part of the run widget** ("Notes ▾  My Mac ▾"): first tried as a separate pop-up before the widget, but the run widget is placed by itself at the title bar's right, so the pop-up sat by the title. A platform hook names no tool: `ConfigType::destination` (`Destinations`: the value key and a function giving choices, answered from a cache so the UI thread never waits on `simctl`).
  - **Markers in Xcode projects** by convention: `@main`'s scheme is its folder's name (a synchronized folder named as its target, the usual layout); tests run the container's scheme (named as the project) with `-only-testing:Folder/Class/method`. A project laid out otherwise can edit the configuration.
  - **The live-preview view menu** is hidden on Swift files without `#Preview` while the editor is alone.
- **Measured:** the fixture's Run script (build and find the app) 6.7 s from nothing; its XCTest ▶ ran `xcodebuild test -only-testing:NotesTests/NotesTests`, 1 test passed, the tree and the gutter's marks filled.
- **Not done:** debugging on a simulator; swift-testing results through `xcodebuild` (its console lines lack module names; XCTest's are read); destinations aren't filtered by the scheme's platforms (the macOS-only fixture lists simulators it can't build for); physical devices; the simulator list appears on the next frame after it's read (no wake).
- **Verified:** unit tests (schemes to configurations, the run/test/simulator scripts, simulators newest first, the fixture's markers); snapshots: the configurations Notes, NotesKit, Shared; "Notes ▾ My Mac ▾" and the destination list (My Mac, the iOS 27.2 simulators…); the XCTest class run from its ▶. The macOS run script run with its launch echoed: built and found `Notes.app/Contents/MacOS/Notes` (the app itself not launched in tests, to keep windows off the desktop). fmt, clippy, all tests.

### D-339 · Themes: TOML files, switched live; Dark and Light (user)
- **What (Chris: "start creating a theme system… using TOML instead of JSON"; ADR 0017):** Chris chose TOML, OxIDE's own key names, live switching, one file for UI and editor colours, and Dark plus Light built in.
  - **`oxide_ui::theme`** (`theme/`): `Theme` parsed from TOML (`file.rs`), 233 colour tokens (`tokens.rs`, `theme::UI_TEXT` etc., each a key like `ui.text`), a `[syntax]` table by capture name, `[icons]` swaps. `extends`, `[palette]` names, references to other keys, `#rrggbbaa`/`rgba()`/`{ color, alpha }`. Problems (unknown keys, bad colours, cycles) are warnings and the rest loads; bad TOML or an unknown base is an error. The current theme is a process-wide `&'static` (an `AtomicPtr`; themes are leaked, a few KB per switch), so the analysis thread's semantic styles read it too. `Token::get()` reads it; `Paint` (token, faded token, fixed) is what widgets keep. `Paint` has no `From<Color>` on purpose: the compiler found every widget that kept a themed colour.
  - **The 27 old constants became tokens; the ~300 literals became tokens** (`ui.*`, `button.*`, `field.*`, `checkbox.*`, `tabs.*`, `editor.*`, `vcs.*`, `diff.*`, `agent.*`, `console.*`, `terminal.*`). A value used for one purpose in several files is one token (`ui.fill` `#393b40`: an unfocused list's selection, chips, tracks). Where a value served two purposes, each got its own (`ui.selection` vs `editor.selection`). Literals left: tests, debug overlays, computed colours, a program's own 24-bit console colours.
  - **Live switching:** `Widget::theme_changed` (default nothing) and `WidgetTree::theme_changed` (every widget, secondary windows too, the window's light/dark appearance, then a full repaint). Kit widgets keep `Paint` (`Panel` background/border/island/backdrop, `Label`, `LabelView`, frames, `ShimmerText`, tab colours, tree colours, the host's clear colour). Widgets with shaped-text caches drop them on the hook (29 of them); `Label`, `Button` and `ShimmerText` key their caches by the colour they used. The run console keeps `Paint` per run, so output already shown follows a switch. The editor clears its shaped lines and restyles. `Analysis::theme_changed` drops semantic styles and asks servers for tokens again.
  - **Icons:** the bundled set is IntelliJ's dark one. `oxide_render::set_icon_palette` swaps `#rrggbb` colours in the SVG source before parsing, cached per palette generation. Light swaps every colour the icons use (31 pairs): IntelliJ's dark → light icon palette where I know it, the rest (purples, yellows, the lighter fills) picked to match.
  - **Workbench:** `appearance.theme` (Settings ▸ Appearance ▸ Theme, a computed choice), the gear's Theme ▸ lists every theme with the current one checked, `themes.rs` reads `<data dir>/themes/*.toml` (a user theme with a built-in's name replaces it), and the settings watcher also watches that folder: saving a theme file re-applies it. Theme problems show as a notice.
  - **Light's values:** frame, editor scheme and ANSI colours are PyCharm 2026.1 Islands Light's, as OpenIDEA's `tokens.css` records them. The rest I picked to match, so check them against IntelliJ: buttons, checkboxes, tabs, diff/merge words, log graph lanes, ref labels, agent colours, rendered doc comments. Light's syntax colours are IntelliJ Light's (keyword `#0033b3`, string `#067d17`, number `#1750eb`, comment italic `#8c8c8c`, function `#00627a`, constant/field `#871094`, annotation `#9e880d`).
- **Verified:**
  - Dark unchanged: release snapshots of 16 scenes (editor, Settings, Go to Class, Find in Files, Commit, Git, Problems, Structure, branches, Find Action, terminal, services, run configurations, selection + find, compact) against the commit before, byte-identical PNGs except where the old build already differed between two runs (rust-analyzer's progress text, Go to Class results, the terminal clock).
  - Live switching: snapshots that start Dark and pick Light from the gear menu, compared with ones that start Light and do the same: 0 differing pixels for the editor (also after rust-analyzer's semantic tokens and inlay hints arrived), only the status bar's progress for Git, Commit, Problems, Structure, services and compact mode, only the prompt's clock for the terminal. Through Settings ▸ Theme ▸ Apply: only focus borders differ, where focus really differs (Apply is clickable only when the theme changes).
  - A user theme (`extends = "Dark"`, palette names, a bold keyword, an unknown key) loads, is listed and checked in the menu, and its unknown key shows in the status bar.
  - Unit tests: built-ins set every key with no warnings; exact colour parsing; `extends`/palette/references/alpha/syntax/icons; warnings vs errors; a folder whose themes extend each other in either order; icon recolouring. fmt, clippy (0 warnings), all tests. `ui-spike` and `kit-spike --verify-partial`: 0 differing pixels. `editor-spike --verify-partial` still stops at D-333's older "`*/` recolours" check (same at the base commit).
  - Cost: `ui-spike --bench-headless` scroll p50 0.71–0.72 ms before and after; the speed-search keystroke is bimodal (0.39 or 0.48 ms) in both builds.
- **Not done yet:** IntelliJ `.theme.json`/`.icls` import (a converter into these keys); metrics and fonts in themes; following the system's light/dark appearance; a theme picker with previews; text weight in Light not re-measured against Core Text (D-069 notes dilation doesn't depend on colour, but light-on-dark and dark-on-light read differently).
- **Revisit:** the Light values above once Chris has looked; tokens that are really one colour (if themes never set them apart, merge them).

### D-340 · Editor splits nest, slide, and take every kind of tab
- **What (Chris's report: tabs behaved differently, splits didn't animate, Split Down landed in the one shared row):** supersedes D-107's flat layout.
  - **Splits nest.** The groups were all in one flex row or column (the first split's direction, the second ignored). Now `groups_box` holds one group or a tree of `kit::widgets::split`s: splitting a group puts a split in its place, the group on one side and the new one on the other, along either axis. Split Down in the right group of a Right split stacks two groups in that column; the left one keeps its height. ⌥⇥ goes through the groups in tree order (`group_order`).
  - **New groups slide in, closed ones slide out**, on the same spring as the tool windows, with an island gap between them and a draggable divider (at least 120 px). The new group takes half its parent group, on the trailing side. While it slides, its content stays at its open size and the pane clips it (D-140). When a group closes, its side slides shut, and once that's done (`settle_splits`, each frame) the split is replaced by the other side. A split that's still closing settles at once if the group inside it is about to be split or closed again.
  - **Every tab can split.** A file still shows again in the new group as another view of its document (D-106). Diff, merge and agent-chat tabs (`add_widget`) **move** into the new group instead (Chris's choice). Their state lives in their widgets, so they can't show twice until that state is separated from the view. **Split and Move** of a group's last tab leaves that group empty (its hint shows) rather than removing it, which would make the move a no-op.
  - **Widget tabs work from any group:** selecting a chat, showing a merge, a tab's spinner and title, and closing a tab when its chat or merge ends all search every group, not only the current one (`select_tab`, `close_tab`).
- **Verified:** a unit test checks that right then down nests (halves, the left group untouched, the bottom group in the right column), that both slide in, that Unsplit slides out and the split gives way, that ⌥⇥ follows tree order, and that a widget tab moves and its group goes when it closes. The tab-menu test covers Split and Move. Snapshots of the app show the bottom group sliding up and settling.
- **Not done:** the remembered state still keeps each group's tabs but not the split tree (as before). No `--verify-partial` step was added: the split widget's drawing didn't change, only the workbench's use of it.
- **Revisit:** if chats or merges get a view separate from their state, let them show in two groups like files.

### D-341 · Xcode projects, step 4: OxIDE as sourcekit-lsp's build server (user)
- **What (ADR 0016's step d; Chris: ask before writing `buildServer.json`, option 2 of three: write and say so, ask, never write):** see `workbench.md`.
  - **Where the arguments come from:** `xcodebuild -dry-run` is gone (Xcode 27: "no longer supported"); `-showBuildSettingsForIndex -json` gives each file's Swift arguments with no build (1.7 s for the fixture's scheme), what Xcode's indexer uses. Asked with `build-for-testing` it includes the scheme's test targets (the plain question leaves NotesTests out, whose tests then couldn't find XCTest).
  - **The server is the `oxide` binary** (`oxide --bsp <container>`, no window), so nothing else is installed; the protocol is LSP's framing (`oxide_lsp::read_message`/`write_message`). Single-threaded: a `prepare` build holds the next request, which sourcekit-lsp tolerates (it cancels and asks again).
  - **Asking:** a `Dialog` from the profile's task, once per run, only when there's no `buildServer.json` at all (another tool's is left alone) and Not Now wasn't said; Not Now is kept in `~/Library/Caches/OxIDE/build-server-declined.txt`, not in the project.
  - **Platform:** `BackgroundTask::take_actions` (a task asking the workbench to perform an action: restart the language servers after writing the file). No tool named.
- **Bugs found on the way:** sourcekit-lsp names files through `/private/tmp`, `xcodebuild` through `/tmp`: the lookup missed and the test file got borrowed arguments without XCTest's paths ("No such module 'XCTest'"), now compared canonically; and Run's and the server's DerivedData folders differed for the same reason (`derived_data` canonicalizes now).
- **Not done:** Objective-C and C files' arguments (`clangASTCommandArguments` is read but untested); watching for new files in a synchronized folder (a restart picks them up; project file changes reset the index); a `prepare` of a target in no scheme builds the first scheme; the server isn't concurrent; Xcode projects' previews (step e).
- **Verified:** unit tests (arguments own and borrowed, the cache round trip, the server's answers to initialize, targets, sources and options, the config naming this program); snapshots on a fixture copy: the question shown, nothing written until answered; Not Now: "No such module 'NotesKit'" in ContentView.swift (no build server), the answer remembered; Set Up: `buildServer.json` written naming `target/release/oxide --bsp Notes.xcworkspace`, ContentView.swift with no problems; in NotesTests.swift `XCTest` and `NotesKit` resolve and a typed `let n: Int = NoteFormatter.bullet("x")` gives "Cannot convert value of type 'String' to specified type 'Int'". `OXIDE_BSP_LOG` showed sourcekit-lsp's requests (initialize, targets, sources, prepare, options). fmt, clippy, all tests.

### D-342 · Xcode projects, step 5: previews (user)
- **What (ADR 0016's step e):** `#Preview` in an Xcode project's target, through the same thunk and host as packages (D-334); see `workbench.md`. The build server's index (D-341) gives the file's target, its scheme and its compiler arguments, so no `-showBuildSettings` round trip.
- **Problems met and how they were solved:**
  - the target's objects weren't found: a project named as its target has a `Notes.build` above the target's own `Notes.build`; the search now wants the folder holding `Objects-normal`;
  - the indexer's arguments carry `-c`, `-emit-const-values`, the index store and dependency outputs, which stop the link or write elsewhere: filtered (`xcode_flags`);
  - in one `swiftc` call with those arguments the driver compiled the thunk to `X-2.o` and linked `X-1.o` (its own plan, `-###`, showed it): compiled and linked in two calls now;
  - **the build server built for every architecture** (`generic/platform=macOS`) while Run and previews build for this Mac, so each rewrote the shared `Shared.o` and the other's compile saw "input file … was modified during the build": the server now builds for `platform=macOS` too, and a compile that still meets a concurrent rewrite is retried (three times, half a second apart).
- **Measured:** the fixture's ContentView preview built in 1.7 s (the scheme up to date).
- **Verified:** a unit test (the flags filter); snapshots of a fixture copy: the Notes preview (the title from the `Shared` package, the bullets from the `NotesKit` framework, a text field and Add), "Tea" typed in the preview's field and Add pressed, the list gaining "• Tea". Package previews unchanged (their path untouched). fmt, clippy, all tests.
- **Not done:** previews of files in targets no scheme builds; iOS-only views (the iOS Simulator is the next phase); a framework target's own previews build its scheme like an app's, untested.

### D-343 · Swift, phase 6: previews on the iOS Simulator (user)
- **What (D-331's plan, phase 6; Chris chose "macOS, then iOS" and approved Apple's private simulator frameworks):** a package's `#Preview` shown on an iOS simulator in the same pane, interactive, rebuilt on save. A device picker in the pane (My Mac, then the simulators); see `workbench.md`.
- **How:**
  - **Display through the app, not the simulator's framebuffer.** The plan was SimulatorKit's display port (IOSurfaces). An iOS host app that renders its own window (`drawHierarchy`) and sends frames over localhost proved simpler and uses no private API for display: the same frame protocol as the macOS host, so the session's reader is unchanged. It shows what the app draws (no status bar or device chrome).
  - **Input through SimulatorKit's private HID client**, from a Mac-side **bridge** (`bridge.swift`) that the session starts in place of the macOS host. The bridge boots the device, installs and launches the app, relays commands and frames, and turns clicks into touches. Found by probing: `SimulatorKit.SimDeviceLegacyHIDClient` is an `NSObject` with `-initWithDevice:error:` and `-sendWithMessage:freeWhenDone:completionQueue:completion:`; `IndigoHIDMessageForMouseNSEvent(CGPoint *, CGPoint *, target, NSEventType, NSSize, edge)` divides the point by the size (its disassembly), so the point goes as a fraction with a 1×1 size; target `0x32` is the touch screen. The device comes from `SimServiceContext` → `defaultDeviceSetWithError:` → `devicesByUDID`. All looked up at run time (`NSClassFromString`, `dlsym`); if a future Xcode moves them, the preview still shows and says its input isn't available.
  - **The thunk** has both platforms' entries (`#if os(macOS)` an `NSHostingView`, `#elseif os(iOS)` a `UIHostingController`); the views are shared.
  - **Platform (no tool named):** `LivePreviewContribution::devices`, `PreviewRequest::device`, the pane's device picker (hidden with fewer than two), and the last choice remembered for new panes. Choosing a device starts the session again.
  - **Names:** devices are shown without their OS where the name is unique ("iPhone 18 Pro"). The full label pushed the toolbar under the view menu, whose clearance also grew from 160 to 180 px.
- **Measured (this Mac, iPhone 18 Pro, iOS 27.2):**
  - first frame from a shut-down device 28 s (the boot most of it); 1.1 to 1.6 s with the device booted (install, launch, connect, first frame);
  - in OxIDE, the package's first simulator build 8.0 s, a rebuild after an edit 2.0 s;
  - the iOS host idle 2.9 % CPU with a capture once a second, **0.3 %** with the back-off (1 s to 8 s while nothing changes);
  - the booted simulator itself about 3 % CPU in the background (315 processes; `ps`'s decaying average).
- **Verified:**
  - **Spike, driven by a script:** the Card preview at 804×1748 (2×); a touch on "Be casual" at its point turned it into "Hi Chris!", "Casual", "Be polite". Simulator.app never opened.
  - **Snapshots of temporary copies of the fixture:** the device list (My Mac, then the iOS 27.2 devices); iPhone 18 Pro chosen and the preview on it; a click in the pane on the button changing its state; typing in the `#Preview` and the simulator preview rebuilding.
  - **Unit tests:** the thunk's iOS entries; short device names; the pane's device picker restarting the session there and remembering it; the iOS deployment target.
  - fmt, clippy, all tests.
- **Not done:**
  - previews of Xcode projects on a simulator (they show on My Mac and say so);
  - a dedicated preview device (the user's own simulator is used, and the app "OxIDE Preview" stays installed on it);
  - the device stays booted when the preview closes (Xcode keeps its preview devices too), costing the ~3 % above until shut down;
  - keys typed into simulator views are mapped for an ANSI layout only;
  - scroll is a swipe, so it has momentum, unlike a trackpad;
  - multi-touch;
  - the app is reinstalled on every build (about 0.5 s).

### D-344 · Editor splits: kept last tab, close all, dragging tabs, no idle scrollbar (user)
- **What (Chris's four requests):**
  - **Closing the last tab in a split:** the tab and its view stay until the group has slid out, not removed first. The closed view is kept (`EditorArea::leaving`); a group that goes takes it along, a group that stays drops it the next frame.
  - **Close all:** with more than one split, each split's tab bar has a close-all button at its far right (`TabBar::on_close_all`/`set_close_all`, tooltip "Close All Tabs in This Split").
  - **Dragging tabs:** every tab bar with a changing list reorders by dragging (Run, Terminal, Build, Find Usages, editors). Editor tabs also move into other splits, over their tab bars or anywhere on their islands. While a tab hovers over a place, the tabs there move aside and a shell-coloured slot as wide as the tab shows where it will land. Both move with an exponential approach, about 120 ms, on timed redraws (idle stays idle). A file dropped on a split that already shows it selects that tab.
  - **No scrollbar while the text fits:** an editor whose text is shorter than its split shows no thumb (and the track takes no click), unless it's scrolled.
- **Choices I made:**
  - The slot is a plain shell-coloured pill, without the words "drop here"; a tab-sized slot has little room for text.
  - The carried tab stays in its bar at 40 % while the slot is elsewhere, rather than following the mouse: a widget can't draw outside its bounds, and a floating ghost would need an overlay.
  - The Debug window's two fixed tabs (Debugger, Console) don't reorder: they're views, not a list.
  - Snapshot input gained `press:x,y` and `release:x,y` (`move:` between them drags).
- **Verified:**
  - Unit tests: the bar's drag (no drag under 4 px, room made, the slot's place and width, off the bar no slot, the reorder on drop, a plain click unchanged); the close-all button; editor tabs reordered in a group, moved to another (the slot there and not in the source), onto a group already showing the file, onto another group's island, the emptied group gone; the last tab kept while its group slides and gone after, the only group's hint at once; the thumb hidden while the text fits.
  - Snapshots: both splits' close-all buttons and tooltip; a split mid-slide after Close All, still showing its tab and text; a tab carried over the other split (slot there, the tab dimmed at home) and within its own bar (slot at the front, the other tab moved aside); no thumb in short files.
  - `kit-spike`, `ui-spike` and `editor-spike --verify-partial`: 0 differing pixels in every step run. `editor-spike` still stops at D-333's older "`*/` recolours" check.
  - fmt, clippy, all tests.
- **Not done:** dragging doesn't scroll a bar whose tabs overflow; tabs can't be dragged out to make a new split or between tool windows; Escape doesn't cancel a drag (release away from any bar does).

### D-345 · Profiles switched live from the title bar (user)
- **What (Chris: "create a profile dropdown next to the branch switcher, so we can cleanly switch between rust and swift"; his choices: live, in place rather than reopening the window; Automatic plus one profile, remembered per project):** see `workbench.md` ▸ Profiles, switched live.
- **How:** every profile contributes when the project opens, and the choice decides which are live. Tool windows and project views are installed once and hidden while inactive; everything else is applied and taken away. I chose this over removing tool windows from the tree: the workbench's tool window bookkeeping is built in one place at startup, and hiding uses the existing "unavailable" path (D-241). The visible result is the same.
- **Cost:** every profile's tool windows are built even if never used. Profiles do no work until active: their tasks don't start, and their `detect` runs once.
- **Platform changes (no tool named):**
  - `profile::ProfileParts`, `activate_each`, `chosen`;
  - `Settings::undeclare`;
  - `ServerConfig` is `Copy`;
  - `Workbench::set_profiles` with `profiles::Base` and an `on_switch` callback for the app.
- **Found on the way:** with project views present (Xcode's), the Project view's files tree sits one level deeper, and rescans after changes on disk didn't reach it. `apply_rescan` now looks there too.
- **Verified:**
  - Unit test: Automatic with two fitting profiles; one alone (the other's window, action, task, settings and excluded folder gone); Automatic again (all back).
  - Snapshots of a temporary folder with both `Package.swift` and `Cargo.toml`: "Automatic (Rust + Swift)" with both tool windows; the menu; Swift (Cargo's window gone, `Cargo.toml` plain TOML); Rust (Swift Package's window gone, `.build` no longer excluded, `Package.swift` with the language's icon).
  - The Rust fixture: "Automatic (Rust)", only Cargo's window.
  - fmt, clippy, all tests.
- **Not done:** run configuration templates are the languages', not the profiles', so Cargo's configurations still show with Swift alone; the picker has no icons.

### D-346 · Swift previews: text fields show focus
- **What (Chris: "the text input is not focusable in the swift preview"):** clicking a SwiftUI `TextField` in a macOS preview took typing but showed no caret and no focus ring, so it looked unfocusable.
- **Why:** the host app is never active, and its window is off screen and never really key, so AppKit drew no caret. AppKit also draws focus rings on a layer of their own, which `cacheDisplay` doesn't capture.
- **Fix (`host.swift`):**
  - the window reports itself key and the app active;
  - the focused control's ring is drawn into the frame (its `focusRingMaskBounds`, rounded, 3.5 pt, `keyboardFocusIndicatorColor`);
  - the canvas losing OxIDE's focus resigns the preview's first responder (`SurfaceInput::Focus` is sent now).
- **Tried first:** toggling the window's key state with the canvas's focus confused AppKit (clicks landed while it wasn't key, and the caret stayed after blur). Drawing the ring in the accent colour also failed, for reasons I didn't find.
- **Verified:**
  - the host driven directly: a click shows the caret and ring, typed keys fill the field and its label, and blur removes both;
  - a snapshot in OxIDE: the field clicked in the pane, "Chris" typed, the ring and caret shown, "Hello Chris" below.
- **Not done:** the iOS simulator's fields weren't retested (focus there is the simulator's own); the ring is drawn for any focused control that wants one, in one shape (rounded rect).

### D-347 · Live previews show the preview's own layer (user)
- **What (Chris: "the update speed of the preview is far off… I would consider the preview to have to be dirty pretty much permanently"):** previews were captured, not shown. The macOS host drew the view with `cacheDisplay` after input (60 fps for 0.6 s) and once a second otherwise; the iOS app drew with `drawHierarchy`, idle backing off to every 8 s. Each frame cost about 7 ms of CPU on the host side alone (measured: 1.7 ms draw, 3.6 ms convert, 1.3 ms compare, at 390×844 pt 2×) before the copy and upload. Anything that changed without input (timers, `TimelineView`, spinners, long animations) updated at 1 fps or slower.
- **Spike (2026-11-25), measured:**
  - **`CARenderer`** of the hosting view into an IOSurface: 0.9 ms a frame, but SwiftUI's text and images didn't come through (a simple view rendered blank). Dropped.
  - **ScreenCaptureKit** of the host's own window: everything correct, 61 fps, 5.6 % host CPU animating, ~0 still; but it needs the Screen Recording permission, even for a window of your own.
  - **A remote Core Animation context + `CALayerHost`** (private; what Xcode's previews do): the view's layer moved into a context of the host's own, shown in another process. Live at the display's rate (107–110 fps on this Mac), no capture or copy at all. Clicks still reach the view (hit testing is by views); two hosts of one context in clipping layers work.
  - **iOS:** SimulatorKit's `SimScreen` gives the device's framebuffer (an IOSurface, 1206×2622 on iPhone 17) once its power is turned on (off on a headless device), with a callback per frame: 0 callbacks while still, ~30 a second during an app launch, 0.5 % CPU.
- **Chris chose** the private `CALayerHost` route over ScreenCaptureKit and its permission ("worth a go").
- **Built:**
  - `oxide-ui`: **native layers** (`kit::native`): `Widget::native_layer`, `WidgetTree::native_layers` (clipped by ancestors, popups cut out), and on macOS `platform::sync_native_layers` (a clipping layer + `CALayerHost` per piece, above the wgpu layer, in a transaction without actions). `SurfaceView::set_layer` shows one where its frame would go. `native::supported()` is false off macOS and in headless snapshots (`host::headless()`).
  - Workbench: `PreviewEvent::Layer`, `PreviewRequest::layers` (`OXIDE_PREVIEW_FRAMES=1` forces frames).
  - macOS host: `"layers":true` moves the view's layer into a `CAContext` and reports `{"event":"layer","context","w","h"}` (again on resize); no frames, no bursts. The old host stays until the new one's layer is in.
  - iOS bridge: shows the device's main screen (its type's `mainScreenSize`) as a layer of its own context, `setContentsChanged` per frame; the app renders nothing (`"layers":true` to it). Its commands now run on the main run loop (Core Animation needs it). Falls back to the app's frames if no framebuffer within 5 s.
  - Frames stay for headless snapshots and other platforms.
- **Verified:**
  - tests: `native::pieces`, the tree's placement (clip, a popup's hole, hidden), `SurfaceView`'s layer rect; `kit-spike --verify-partial` 0 differing pixels; workspace tests, clippy clean;
  - **live in OxIDE (macOS):** the GreetingCard preview with a `TimelineView` clock added (temp copy) ticked continuously in the pane (38.82 → 39.36 s between captures; the window streamed at ~98 fps), placed at the rect OxIDE computed;
  - **iOS:** the new bridge with `"layers":true` on iPhone 17: the device's real screen (status bar, island, the ticking clock) at 60 fps through a `CALayerHost`, bridge 0.7 % CPU;
  - headless snapshots still show frames, on My Mac and iPhone 17.
- **Not verified:** the screen was locked during the live run, so OxIDE's own drawing wasn't presented. These weren't seen:
  - the layer next to OxIDE's drawing (border, popups' holes);
  - clicks through OxIDE's pane in layer mode (clicks into the host were checked in the spike);
  - AppKit's own focus ring (the drawn one is for frames only);
  - the old-host hand-over on rebuild;
  - CPU with OxIDE running.
- **Risks:**
  - `CAContext`/`CALayerHost` and SimulatorKit's screen API are private and may change with an Xcode or macOS update. Without them, previews fall back to frames.
  - A layer can't be covered by anything OxIDE draws: anything other than a popup over the pane (a drag image, a sliding panel) would show under it.
  - The layer moves in the Core Animation transaction after our frame, so it may lag our drawing by a frame while the pane moves.
- **Revisit:** if Apple changes the private classes; when other platforms get previews (frames there); if overlapping UI needs more than popup holes.

### D-348 · Layer previews lay out in the pane's room
- **What (Chris, after D-347: "still very slow, and now flashes sometimes… entering text, pressing buttons, any interactions"; slow meaning interaction lag, macOS):** the host sized its window to the view (`fittingSize`) and OxIDE centred the layer by that size. A change of the view's size (a button's label, typed text) then landed in three steps:
  1. SwiftUI laid it out in the old window;
  2. the host noticed the new size, up to a second later (its idle check; input checked too early, before SwiftUI updated);
  3. OxIDE moved the layer a frame or more after that.

  Each step moved the content: lag and flashes. With frames all three landed in one picture, so this was new with D-347.
- **Measured first** (the real host and the fixture's library, shown through a `CALayerHost` in an off-screen window, captured with ScreenCaptureKit): a click showed in ~15 ms, about 64 fps, no blank frames. Under a 120 Hz flood of mouse moves (as OxIDE sends), clicks took ~40 ms and the frame rate fell to 39 fps, since each move made the host measure the view. The size reports came 0.3–1 s after the clicks that changed it.
- **Fix:** OxIDE tells the session the pane's room (`PreviewSession::set_canvas`: the canvas less the 8 px margin, when it changes); the host's window is that size, with `NSHostingView.sizingOptions` cleared so the view can't resize it, and SwiftUI centres the view in it. Content changes are laid out entirely in the host, in one commit; the layer only moves when the pane does. The host no longer measures the view in layer mode (moves cost nothing). The pane draws no border round a layer. Frames (headless) and the iOS screen are unchanged.
- **Verified (harness):** the window stays the canvas size, clicks show in ~15 ms and the card re-centres in the same frame (no intermediate positions), 0 blank frames in 8 s.
- **Not verified:** in OxIDE's live window (I didn't open one on Chris's desktop again); Chris to try.

### D-349 · Layer previews: the layer stays in the context
- **What (Chris, after D-348, with a screen recording: "definitely improved the performance, but the problem remains"):** typing into a preview's text field blanked the whole preview, sometimes for up to a second, then it came back with the text in.
- **Why:** AppKit puts a view's layer back in its parent's whenever it rebuilds the window's layers, and a text field does that when it starts editing and on each keystroke. The view's layer then left the host's `CAContext`, so the pane's `CALayerHost` showed nothing until the host took it back (its next command, or its one-second check).
- **Reproduced** with the real host and a notes preview like Chris's (temp copy of the fixture: a list, a `TextField`, an Add button), shown through a `CALayerHost` in an off-screen window, captured with ScreenCaptureKit, typing "Hello there": blanks on the click and on keys.
- **Tried:**
  1. taking the layer back before each Core Animation commit (a run-loop observer at order 1 999 999) and after each event. Fewer blanks, but AppKit sometimes commits in its own display cycle first: about 1 blank frame in every other run;
  2. a `CAPortalLayer` mirroring the view into the context: blank (an object reference doesn't reach across contexts);
  3. hosting the window's own context (`layer.context`, which is `_windowLayerContext`): live (the clock at ~100 fps), but a text field's editing never showed (the field editor isn't drawn into that context);
  4. the window's root layer in the context: AppKit re-attached it hundreds of times a run.
- **Fix:** the preview view sits in a `Holder` view whose backing layer (`Refusing`, a `CALayer` subclass) refuses that one layer, however it's offered (`addSublayer`, the `insertSublayer` variants, `replaceSublayer`, `sublayers`). AppKit's attempts (13 per run) do nothing and the layer never leaves the context. The checks from (1) stay, in case the view's layer is replaced.
- **Verified (harness):** 0 blank frames in 13 runs (typing, the Add button growing the list, the clock); the text and the new note show; the clock at ~63 fps.
- **Not done:** AppKit's own focus ring round a field doesn't show in layer mode (it's drawn outside the view's layers; the caret does). In OxIDE's live window this is for Chris to try.

### D-350 · Previews: AppKit's own focus ring, and Xcode projects on a simulator
- **What (Chris: "the missing focus ring is a real pain point… I really want the proper focus ring though, not an approximation. I think the path to victory is in tricking macOS to draw it, even offscreen"; and "I can't actually test with iOS?", which was the Xcode-project gap from D-343):**
- **Focus ring, found:**
  - in a really key window (a test window brought to the front once, with Chris's OK), a text field's ring is a layer AppKit adds to the window's *root* layer, named `NSAutomaticFocusRing`, not part of the field;
  - off screen, AppKit draws it once `NSApp.keyWindow` is the window (it asks the app, not the window's `isKeyWindow`), with the window also saying it looks key and active (private `hasKeyAppearance`, `_hasKeyAppearance`, `_hasActiveAppearance`, `_hasActiveAppearanceIgnoringKeyFocus`) and visible (`occlusionState`). Notifications weren't needed;
  - shown through the context, the ring was drawn but outside it.
- **Focus ring, built:** `HostApp` returns the canvas as `keyWindow`/`mainWindow`; `Canvas` has those overrides; on every pass of the run loop and after each event the host moves `NSAutomaticFocusRing` layers into a layer of its own inside the shown one, flipped as the window's root is. Moved, not copied, so AppKit still draws, animates and removes the real ring. A drawn approximation tried first (a shape layer in the focus colour) is gone; headless frames still draw one (`cacheDisplay` misses SwiftUI-drawn layers).
- **Verified (harness):** the real ring round the preview's field when clicked, while typing; gone when the canvas loses focus.
- **iOS in Xcode projects, built:**
  - the scheme is built for the simulator (`platform=iOS Simulator,id=…`);
  - the file's index arguments (always this Mac's: `-showBuildSettingsForIndex` ignores `-destination` and `-sdk`) are moved over (`for_simulator`): the SDK, an iOS simulator target at the SDK's version, `Debug` → `Debug-iphonesimulator`, `MacOSX.platform` → `iPhoneSimulator.platform`, the headers' overlay folder (named `…-VFS-iphonesimulator` there), no macOS stat cache;
  - the target's objects from that configuration, through the same bridge as packages. A scheme that can't build for iOS says so.
  - Also fixed: the target's own objects were looked for under Rust's `aarch64`, not Xcode's `arm64`, so they were never linked.
- **Fixture:** `fixtures/xcode-app` is multiplatform now (`SDKROOT = auto`, `SUPPORTED_PLATFORMS` with iOS, iOS 17, iPhone and iPad, its package `.iOS(.v17)`), as Xcode's app template is; it was macOS-only, so it couldn't preview on iOS at all.
- **Verified:** a test of the argument move; snapshots of the fixture's `ContentView` preview on My Mac and on iPhone 17 (the package's title, NotesKit's bullets, iOS's field and Add).
- **Not verified:** live in OxIDE's window (Chris to try); a real-world Xcode project with more build settings than the fixture.

### D-351 · Double-clicking the title bar zooms the window
- **What (Chris: "I can't double click the title bar to maximise the window"):** the main window's title bar is transparent over OxIDE's view, and its title row has widgets (branch, profile, run, settings) that take clicks. So clicks there reach our view, not AppKit's title bar, and a double-click did nothing. It used to work through the `NSToolbar` that D-190 removed; workbench.md still said it was AppKit's.
- **Fix:** `KitWindow` takes a left double-click in the title bar (above `titlebar_height`, not in full screen) that no widget handled, and `platform::title_bar_double_clicked` does what System Settings says (Desktop & Dock ▸ "Double-click a window's title bar to"): `AppleActionOnDoubleClick` "Minimize" minimizes, "None"/"Do Nothing" nothing, "Fill" AppKit's `_zoomFill:` (private; a zoom if it's missing), else (unset, the default, or "Maximize"/"Zoom") `performZoom:`; the older `AppleMiniaturizeOnDoubleClick` too. No-op elsewhere.
- **Not verified:** the double-click itself. An off-screen replica window can't be clicked (AppKit kept part of it on screen, and events at an off-screen point reach no window), and I didn't send real mouse events to Chris's screen. Chris to try. If AppKit also turns out to act on it, the two zooms would cancel and nothing would seem to happen; that would say so.

### D-352 · Live previews in a Preview tool window, sent from the gutter (user)
- **What (Chris: "instead of an Editor/Preview split, I think I would prefer if simulator was a dedicated right hand panel that we can send previews to with a play button next to the preview macro, like a test"):**
  - live previews (Swift's, on My Mac or a simulator) show in a built-in **Preview** tool window at the right (`preview_panel.rs`, stripe "Pv", the `preview` icon), offered while a profile has live previews (`tool_window_available`, synced on profile switches);
  - the gutter marker beside each `#Preview` is the run ▶ (`gutter_run`), and clicking it sends that preview to the window and shows it: no menu, since there's one thing to do;
  - the window keeps what it was sent, live (built again on save or a typing pause, read from the file's editor wherever it's open), whichever file is in front. A file closed keeps its preview as it was (its text from disk). Another preview of the same file is picked in the same session; another file's starts a new session, stopping the last;
  - the toolbar is the old pane's (preview, device, Dark/Light, Refresh, status), without the view menu.
- **Gone:** the live kind of the Editor/Preview split (`PaneKind::Live`, `PreviewContent::Live`, `show_live_preview`); Swift files open with the editor alone. Markdown keeps its split (a different kind of preview).
- **My calls (Chris can change them):** the window keeps the sent preview rather than following the front file; a ▶ sends at once (a test's ▶ has a Run/Debug menu); which preview was sent isn't remembered across restarts (the window's open state is, as any tool window's).
- **Verified:** tests (sending, a hidden window running nothing, the session starting when shown, frames, input, picking another preview in the same session, Refresh, Dark, the file closed, another file replacing it, devices); a snapshot of the Xcode fixture's ContentView with ▶ clicked (the Notes preview built in the window, the editor at full width).

### D-353 · macOS previews in a window, with a resize corner; more room round previews
- **What (Chris: "more padding to the frame"; "when in macOS mode, can we get a real window wrapper like in Xcode?"; "an obvious curve to the bottom right of the window allowing us to drag to override the dimensions of the window"):**
  - **Padding:** the room kept round a preview is 24 px a side (`SURFACE_MARGIN`; 8 before), for frames and layers alike.
  - **A window round macOS previews**, made in the host from AppKit's own parts, measured off a real titled window on this macOS (32 pt title bar, 16 pt corners, close button at 9,9): the real traffic-light buttons (`NSWindow.standardWindowButton`; their actions cleared), the title bar's font, the preview's name as the title, continuous 16 pt corners, a separator hairline, a window shadow. The view sits in it at its own size (`sizingOptions = .intrinsicContentSize`, hugging 600 and compression 700 against the room's required limits; 480×360 for a view without one), centred in the room, all by Auto Layout, so content changes land in one pass, with no flicker (D-348). It's what the host shares (the layer that stays in the context, D-349; the focus ring adopted into it, D-350).
  - **The resize corner:** a 3 pt curve concentric with the bottom-right corner; dragging it sizes the window (twice the pointer's move, since it's centred; at least 160×72, at most the room) through constraints at priority 950 over the view's own size, and the view lays out in it. Double-click: the view's own size again. The size goes to the session (`{"event":"window"}`) and comes back in `load`, so it survives rebuilds.
- **Found:** a plain `NSView` in the host got no clicks: AppKit treats every click in the never-really-active window as a first click, which views must accept (`acceptsFirstMouse`); SwiftUI's do.
- **Verified (harness):** the window with real traffic lights, title, corners and shadow; dragging the corner 50 pt grew it 100 pt each way (the view centred in it), the double-click restored it; AppKit's focus ring and typing still show inside it.
- **Not done:** the frames path (headless snapshots) shows the bare view, no window; the grip doesn't change OxIDE's pointer to a resize cursor.

### D-354 · Carried tabs follow the pointer; ⌘←/→ keep to the wrapped row
- **What (Chris):**
  - "When dragging tabs we don't see the actual tab, the tab should be picked up by the mouse and stay with the mouse at all times until dropped, in addition to the empty spot indicator."
  - "The empty spot indicator always animates in from the left. It should not animate its initial position, only when the spot changes."
  - "Text inputs: cmd + left/right should go to the start/end of the current line, not to the start/end of the whole text."
- **Tabs:**
  - the carried tab is an overlay (`TabGhost`: a focused tab with a shadow, `Placement::At`, not hit-testable) shown when a drag starts, held where it was pressed, moved with the pointer (`EventCx::move_overlay`, new), closed on release, so it shows over other groups too;
  - the slot started from x = 0 (`shown_gap`'s rest value) and eased from there; now a slot appearing takes its place at once and only its width opens; moving between slots still slides.
- **Text:** the inputs meant are soft-wrapped editors (the agent prompt: one long paragraph is one line over several rows), where ⌘←/⌘→ (and Home/End) went to the whole line's start or end, so the text's. Now on a wrapped line they go to the row's start or end (the end before the next row's start, as vertical moves keep it); a line's first row keeps smart Home. As macOS text views and IntelliJ's soft wraps do. Single-line fields were right already.
- **Verified:** a snapshot mid-drag (the tab at the pointer, the slot after the other tab); a test of ⌘←/⌘→ on a wrapped row; the slot's in-place opening isn't visible in a still.

### D-355 · Preview panel: refresh icon, resize curve outside the window, build progress
- **What (Chris):** "replace the Refresh button with a refresh icon button"; "the curve to resize the macOS window… can we have it fall just outside of the window instead, so it's clear that it's not part of what's being built?"; "when it's loading we just get Building, but Xcode shows us the things it's building… a line below the panel titlebar… and a spinner".
- **Refresh:** an `IconBar` with the refresh icon, "Refresh" its tooltip.
- **The curve:** concentric with the window's 16 pt corner, 6 pt outside it, in a 40 pt view on the stage (not the window, whose bounds would stop clicks), taking clicks only near the curve outside the window (`hitTest`), so the preview's own corner stays the preview's.
- **Progress:**
  - `Spinner` is a kit widget now (the working tab's, D-131);
  - the pane has a row under the toolbar, over the canvas's 24 px top margin (absolute, so nothing moves when it shows), with the spinner and the step, while the session says it's working; hidden when ready or failed (failures stay in the toolbar's status);
  - the session reads its tools' output as it comes (`run_streaming`) and turns lines into steps (`step_of`): `swift build`'s `[2 / 6] Greeter`, `xcodebuild`'s tasks (`SwiftCompile` → "Compiling ContentView.swift · Notes", `SwiftEmitModule`, `CompileC`, `Ld` → "Linking …", `CodeSign`, `ProcessInfoPlistFile`, `Resolve Package Graph`…; `-quiet` dropped to get them), its own ("Compiling the preview", "Linking the preview") and the simulator bridge's (`{"event":"progress"}`: starting the simulator, installing, launching); repeats are skipped, and only the newest build's reach the pane.
- **Verified:** a test of the line parsing; a snapshot mid-build (spinner, "Compiling the preview", the refresh icon); the curve outside the window and a drag from it (harness).

### D-356 · The title bar's zoom animates with the content
- **What (Chris: "when double clicking the window enlarges, but the IDE stays in its initial small position until the animation finishes, at which point it jumps… let's get those animating together"):** D-351 called AppKit's `performZoom:`, whose animation resizes the window without our content following until it ends.
- **Now:** `KitWindow` runs the zoom itself: `platform::zoom_frames` gives the frames (to the screen's visible frame; already there, back to the frame kept from before, else three quarters of the screen, centred), and each frame's update sets the next one (`set_window_frame`, 0.28 s, cubic ease in and out). Each step is a resize: the host draws it at once and presents it in the resize's Core Animation transaction (D-048), as in a live resize, so the window and the IDE move together; the steps follow the display. Fill is treated as Zoom (both end at the visible frame). Minimize stays AppKit's.
- **Not verified:** live (it needs a real window on Chris's screen); the green button still uses AppKit's own zoom.

### D-357 · Fast preview refresh; simulators readied early
- **What (Chris):** "on any change to the code it rebuilds the whole thing, Xcode manages to have a relatively fast refresh — can we achieve that?"; "iOS simulator bootup is horribly long… I assume Xcode is using some pared-down version of iOS".
- **Measured before** (Xcode fixture, an edit to the previewed file): a 1 s typing pause, `xcodebuild` 0.9 s, the thunk's compile 0.28 s and link 0.23 s, a new host 0.3 s to its first frame: about 2.7 s. The simulator, cold: `simctl boot` 0.4 s and booted 1.4 s later, but the first install waited 7.7 s for its services to settle, and launching took 2.2 s; warm, install 0.6 s and launch 0.2–0.6 s. There's no lighter iOS for previews: Xcode runs the same runtime, keeps a preview device booted with its agent running, and loads new code into it.
- **Built:**
  - **a recipe and a compile:** `prepare` (the tools' build of the target, `swift build`/`xcodebuild`, and the commands making a preview library, with placeholders for the thunk, object, library and module) is cached with a stamp of the project's other sources and manifests (`sources_stamp`, the previewed file left out: it's compiled into the thunk anyway) and the device; an edit with the stamp unchanged only runs `compile` (the thunk, its module `OxidePreview<n>` per build so libraries can share a host). Refresh (`PreviewSession::rebuild`, new) prepares again;
  - **the host kept:** a new build's library is loaded into the host showing when it runs the same program (`show_built`): no new process, so the window, its size, the simulator app and the bridge stay; hosts `dlopen` with `RTLD_LOCAL`, and the macOS host keeps its context and run-loop observer across loads;
  - **a shorter pause:** 0.4 s of no typing (was 1 s);
  - **simulators readied early:** a preview starting on a simulator boots it at once and, if the preview app is built, installs it (`prepare_simulator`), in parallel with the build; the bridge doesn't install an app that's already the same (its executable compared).
- **Measured after:** an edit 0.53 s from typing pause to a new library loaded (no `xcodebuild`, no process), on My Mac and iPhone 17 (the edit shown: a title made italic); a cold simulator's first preview: the bridge's first frame 2.4 s after starting (the boot overlapped a 7.7 s build that included building the preview app and bridge once).
- **Not done:** Xcode's literal hot-reload (a string or number changed without compiling), the next step if 0.5 s isn't quick enough; an edit to another file still builds the target.

### D-358 · Tab drags a quarter in, end padding, a lag-free launch, the curve's states, a smooth zoom
- **What (Chris):** tabs should give way a quarter of the way into them (not half); no padding after the last of scrolled tabs; "on launch of the app the app lags for a good while… since we brought in the sim"; a hover and active state for the resize curve; "enormous lag when we maximise + return… when resizing manually is so smooth".
- **Tabs:** `slot_at` counts a tab as passed at a quarter of its width from the side the pointer comes from (after the slot at ¼, before it at ¾; ½ when no slot shows yet); `total_width` adds the 6 px start pad at the end too.
- **Launch:** a live launch traced (`OXIDE_TRACE_STALLS`, with Chris's OK) stalled once, 280 ms, on the first frame: the gutter's run and preview markers, found on the UI thread for files under 2,000 lines, the first time paying for the Swift grammar's queries. Chris runs a debug build, where that's several times longer. All files' markers are now found on a worker (`runnables_found` carries the preview markers too), shown once found; without a waker (tests), still inline. Also: the simulator bridge powered every display the device has (its own, CarPlay, an 8K external) and left them on; now only the main one, and none once the preview's gone (a host's input is closed and it's given 300 ms, on a thread of its own, before it's stopped). A stray test host of mine was running too, stopped.
- **The curve:** tertiary at rest, secondary when hovered, the accent colour and 4 pt while dragged. The host works out the hover itself (OxIDE's mouse moves are synthetic, which tracking areas don't see); leaving the canvas sends `exit`.
- **Zoom:** traced live (Window ▸ Zoom from `OXIDE_START_ACTIONS`, with Chris's OK). Two causes: each step drew twice (the frame that set it, at the old size, then another on AppKit's resize event), and while "resizing" the host waited 200 ms for resizes to settle before any frame, which only AppKit's live resize events cut short, so every step waited. Now the host runs the zoom (`Cx::zoom`): at the start of a frame it sets the window's frame (not displayed by AppKit), takes the new size at once and draws that frame once, presented with the resize; the matching resize event is skipped; the next step comes a display frame on. Measured: a frame for every step, 4–8 ms apart, 2 empty frames (122 before pacing). Window ▸ Zoom is OxIDE's action now (`window.zoom`), animated the same way.
- **Verified:** a test of the quarter rule; workspace tests; the live traces above. Not seen by me: how smooth the zoom and the curve's states look.

### D-359 · Chat text selects and copies; code blocks have a copy button
- **What (Chris: "I can't copy text in the chat log… and when we hover on a code snippet we should get a copy icon on right"; then, of text clipped short of the button: "we should be able to draw shapes on top of text, with a gradient fade out underneath the copy symbol"):** chat messages (and every Markdown view: documentation popups, the Markdown preview) are `DocPopup`s, which had no selection at all.
- **Selection:** a drag selects (positions as laid block, code line and byte, ordered as the text reads; above a block its start, past the last its end), a double-click a word (or a run of other non-space characters), a triple-click a paragraph or code line. The view takes focus when clicked, so ⌘C copies (`COPY`, validated while there's a selection; paragraphs joined by a blank line, code lines by a newline) and ⌘A selects all. Drawn under the text row by row, in the focus colour or grey; `ShapedLine::spans(from, to)` (new) gives a range's parts per wrapped row, each row's width now kept (`row_widths`) for selections that run to a row's end. In place (a chat message), a plain click no longer passes through to let a focused field go: it starts a selection and takes focus.
- **Copy button:** hovering a code block shows a copy icon at its top right (22 pt, 4 pt in, centred in a short block); a click copies the block and shows a tick for 1.5 s. It's on a layer of its own (`Scene::push_layer`) over the text, on the block's colour, the text fading out under it over 24 pt (16 strips of rising opacity, the last piece rounded to the block's corner). Shapes paint under text within a layer, which is why it needs its own. A hover change repaints the block; a sideways scroll repaints the button's column after its blit (`kit-spike --verify-partial` caught that).
- **Verified:** a test (a drag from prose into code, a double-click's word, the copy text); snapshots of the Markdown preview (a selection over wrapped rows, the button with the fade); the kit and UI verifiers clean.

### D-360 · Wakes merge; the Swift profile's poll stops walking the folder
- **What (Chris: "the sim is still blocking the UI thread on launch", then "I got the spinning beach ball for around 15 s… the logs were coming as the app was completely non-interactive"):** Chris's stall trace had no single long stall but thousands of `wake: run_tasks took 2–15 ms` lines, plus 11–15 ms `will_draw` frames.
- **Cause 1, wakes never merged:** every `Waker::wake` posted its own event, and each ran the workbench's whole `wake`. A burst (a watcher's events, a build's or the simulator's output line by line, preview frames) queued thousands of wakes, and the UI thread worked through them back to back, too busy to take input. Now a wake already on its way absorbs the ones after it (`WAKE_PENDING` in `host.rs`). It's cleared, with `swap` for ordering, just before the view handles it, so a wake sent meanwhile posts again and is never lost. Every `wake` drains its channels fully; the one single-message read is a one-shot result.
- **Cause 2, the Swift profile's poll did file work:** `SwiftPmSync::poll` found the active Xcode container on every wake, walking the folder three levels deep, twice. It also read `buildServer.json`, compared it and rewrote it. Now the container is found when the setting or the folder's containers change (`xcode::pick` on the containers already found), and `buildServer.json` is checked once per container and after the file changes. File changes under build output (`.build`, `.swiftpm`, `DerivedData`, `build`, `.git`) no longer make the Xcode view re-read the project files.
- **Verified:** workspace tests, clippy, `kit-spike --verify-partial`; a traced snapshot of a temp copy of `fixtures/xcode-app`, with no slow wake steps. **Not verified:** Chris's own project with the simulator, which the fixture doesn't reproduce. The 11–15 ms frames are probably the iOS host's frames (5 MB each) uploaded when the simulator's screen isn't available as a layer; with wakes merged, a burst of them costs one upload per frame drawn, but that's unconfirmed.

### D-361 · Previews build with Xcode's compiler; blits stay inside the back buffer
- **What (Chris):** after D-360, a preview failed: building the preview host gave `unknown argument: '-target-arch-variant'` dozens of times, then `cannot find type 'CGFloat'`/`'Data'`/`'NSHostingView'`. Then OxIDE panicked in wgpu: a `blit` copy of rows 0..3888 from a 2448-row texture.
- **The compiler:** with the Automatic toolchain, `tool_for("swiftc")` takes whatever `swiftc` comes first on PATH. In Chris's shell that's swiftly's shim (6.2.3 and 2026 snapshots), which can't read Xcode 27.2's SDK, so Foundation and AppKit didn't import. On my PATH `/usr/bin/swiftc` comes first, which is why I never saw it. Reproduced: swiftly's `swiftc` gives 132 errors on `host.swift`, Xcode's none. Previews always build against Xcode's SDKs, so they now use `sdk_tool_for`: the chosen toolchain if one is chosen, else the selected Xcode's (`…/XcodeDefault.xctoolchain/usr/bin`), else as before. This covers the host, the iOS host and bridge, and the preview library builds. Other Swift tools (sourcekit-lsp, `swift build`, runs) still follow Automatic as D-331 says. The host cache is keyed by the compiler's path, so the next preview builds a fresh host.
- **The blit:** a scrolled rect is measured in the layout's size, which during a resize or zoom step can be ahead of the back buffer's. `Renderer::blit` now clips the rect to both textures, so the blit can't reach past them. The frame that follows repaints at the new size anyway.
- **Verified:** the two compilers on the host source, as above; workspace tests, clippy, and the three `--verify-partial` runs clean. **Not verified:** the panic's exact sequence (I couldn't reproduce it); a preview in Chris's project; the 270–490 ms input → present stalls in Chris's trace while the failed build's long error was showing.

### D-362 · Long code blocks fold; the copy button's fade is round
- **What (Chris):** "for snippets we need to set a max default size with an expand button at the bottom too. Also the hover on snippet should appear at top right, and have a sort of radial opacity fade, I don't want it to go down the entire right side of a large snippet."
- **Folding:** in every `DocPopup` (chat messages, documentation popups, the Markdown preview), a code block over 12 lines (`MAX_CODE_LINES`) shows its first 12. The last fades out over 28 px, above a 22 px bar under a 1 px rule: "⌄ Show all N lines", or "⌃ Show less" once unfolded (a new `chevronUp.svg`, JetBrains' chevron turned over). A click toggles it and asks for layout, so a chat message grows in place. Which blocks are unfolded is kept by block index, so a streaming message keeps it. Hidden lines aren't hit-tested (selection, ⌘-hover); Copy still copies them all.
- **The copy button:** always 4 px in from the top right (a short block used to centre it). Under it, instead of a 24 px strip fading down the block's whole right side, a round fade: a circle of the block's colour, blurred (`Quad::blur`, solid to the button's edge, gone 20 px out). Two non-overlapping clips keep it off the block's rounded corner, where it would square the corner off. A sideways scroll repaints the area round it (and a folded block's bottom fade) after its blit.
- **Verified:** a test (folds at 12 with the bar, the button 4 px from the corner, unfolds to 30 lines on a click and folds back); snapshots of the Markdown preview of a temp file, showing the bar, the fade, and the button over long lines with the text fading round it only; workspace tests, clippy, and the three `--verify-partial` runs clean. Not seen by me: how it looks in a live chat.

### D-363 · Preview builds name the macOS SDK
- **What (Chris):** after D-361, a macOS preview failed with "unable to load standard library for this target".
- **Why:** D-361 gave preview builds Xcode's compiler by its full path (`…/XcodeDefault.xctoolchain/usr/bin/swiftc`). Unlike xcrun's shim (`/usr/bin/swiftc`), that binary isn't told an SDK, and on Apple platforms the standard library is in the SDK. Reproduced: `swiftc` by that path without `SDKROOT` fails on the host source with exactly this error, and with it compiles. My own check for D-361 showed this error and I misread it as passing.
- **Fix:** every preview build goes through `run_streaming`, which now gives a `swift`/`swiftc` that names no SDK (no `SDKROOT`, no `-sdk`) the macOS SDK of the Xcode the compiler comes from (`….app/Contents/Developer/Platforms/MacOSX.platform/…/MacOSX.sdk`), else xcrun's. Simulator builds already set theirs; `xcodebuild`, `xcrun` and `codesign` are left alone.
- **Verified:** the compile with and without `SDKROOT`, as above. A snapshot of a temp copy of `fixtures/swift-package` from a cold start (the gutter ▶ clicked): host compiled 3.7 s, `swift build` 5.0 s, preview library 2.5 s, built in 11.9 s, first frame 440 ms later, the card showing. Workspace tests and clippy are clean. Not verified: an Xcode project's macOS preview, or Chris's project.

### D-364 · One scroll axis per gesture; the fold bar is plain text; the copy fade comes from the corner
- **What (Chris):** "the show x lines control… just text that gets lighter on hover, no button shell, and please remove the divider… the gradient is enough"; "scrollviews in scrollviews… once there's a clear winner for which way we intend to scroll it doesn't allow scrolling in the other axis… scroll in a code snippet in agent chat, and it's scrolling the agent chat itself too"; the copy button's fade as "a radial gradient… so that 0.5, 0.5 is the top right corner of the snippet… masked so only appearing within the snippet container".
- **Scroll axis:** a code block in a chat message takes a scroll's sideways part and passes the event on, so the chat moved with the vertical part of the same gesture. Now `WidgetTree::scroll` locks each trackpad gesture to one axis, as `NSScrollView`'s predominant-axis scrolling does:
  - the first 4 px of movement decide the axis (until then, the larger one so far);
  - the other axis is dropped until the gesture ends, momentum included;
  - a new gesture decides again: winit's `TouchPhase::Started` (`scroll_began`) unless it comes within 40 ms of the last event (momentum starting as the fingers lift), or any 150 ms pause;
  - mouse wheels (line deltas) are unchanged.

  This applies everywhere, editors too, which now scroll on one axis per gesture like other Mac apps.
- **The bar:** no rule above it and no hover shell. The label and chevron are secondary text (the chevron at 70 %) and turn full text colour when hovered.
- **The copy fade:** a blurred circle of the block's colour centred on the block's top right corner. It's solid out to the button's far corner and gone 24 px past it, clipped to the block's lines and kept off its rounded corner. A sideways scroll repaints its reach.
- **Verified:** a test of the axis lock (drift dropped, momentum keeps the axis, a new gesture and a pause re-decide); snapshots of the Markdown preview (the bar without the rule, the text fading from the corner and untouched by the fourth line); workspace tests, clippy, and the three `--verify-partial` runs clean. Not verified: the lock on a real trackpad. Snapshots can't send phased gestures, so how 4 px and 150 ms feel is untested.

### D-365 · The resize curve's states are greys, eased
- **What (Chris):** "let's not do blue for the curve active colour, just make the hover about half the intensity up from normal… and make active the current hover colour… a very slight eased animation between those states."
- **How:** the curve has a level, 0 at rest, ½ hovered, 1 while dragged. Its stroke blends from tertiary to secondary label grey by that level (so dragged is the old hover colour, and hovered is halfway), 3 to 4 pt wide. A change of state eases it there over 0.15 s (ease-out cubic), stepped by a 120 Hz timer that stops once it arrives. There's no accent colour.
- **Verified:** the host source compiles (`swiftc`); workspace tests and clippy are clean. Not seen by me: the animation itself.

### D-366 · Drawing only what's repainted: culling by damage, incremental layout
- **What (Chris):** "look for opportunities to optimise the UI so that it's even faster at drawing — a very comfortable 120fps at all times" (nothing was called slow).
- **Measured first** (live windows with Chris's OK; a temp copy of `fixtures/axum-service` plus a 12,431-line file; `OXIDE_BENCH_ACTIONS`, then `sample`):
  - scrolling 24 px a frame: 0 dropped, frame CPU mean 1.06 ms, p99 2.67 (paint 0.73);
  - caret moves: mean 2.0 ms, p99 3.9 (layout 0.5, paint 0.87);
  - newline and delete each frame: mean 0.85 ms.

  All well inside 8.33 ms, the main thread about 85% waiting for vsync. Of the active time in the caret profile, paint was the largest part and about a third of the editor's was the minimap reading and hashing the ~240 lines it shows, on every repaint.
- **Finding 1, everything was drawn for any repaint:** a widget touching a damage rect drew all it shows, and the scene kept it all, clipped only to the damage's bounding box (for a caret move, from the caret's row to the status bar). Now the scene drops quads and sprites outside the damage rects, `paint_line` skips whole lines outside them, and the editor skips its minimap and pulls syntax styles only for rows being repainted (rendering.md §2.4). `line_spans` now holds what each row was last painted with, which is what `restyle` compares against.
- **A mistake caught by measuring:** my first row test counted the minimap's column (repainted every scroll frame) as touching every row, twice over: the row's rect ran the editor's full width, and the culling's 2 px margin made adjacent rects overlap. A temporary counter showed 30 rows highlighted per scroll frame (about 0.47 ms). Rows are now tested over the gutter and text only, against the exact rects: 6,433 rows down to 1,400 over the same 3 s scroll.
- **Finding 2, every layout was a full layout:** any `get_mut` asks for layout, and each pass set every widget's style, which marks every node dirty. Now a style is set only if it changed, and only widgets changed through `get_mut` are marked for measuring; `set_needs_layout` still lays out everything. `OXIDE_VERIFY_LAYOUT` compares each incremental layout with a full one.
- **Also:** the minimap's line hashes are kept per version of the text, so a scroll reads only lines new to it.
- **Measured after:** the screen had locked by then, so no frames were presented and the editor had no focus. Under those conditions, same machine and runs interleaved, the scroll bench's paint went from 1.69–1.82 ms to 1.12–1.13 ms (about −36%), its total from 2.5 to 2.0 ms. The caret and edit benches did nothing without focus (layout 0.001 ms before and after), so **the caret-move and layout gains are unmeasured**; so is everything live. `/tmp/oxide-base-target/release/oxide` is the build before, for comparing once the screen is unlocked.
- **Verified:** workspace tests with `OXIDE_VERIFY_LAYOUT=panic`; the three `--verify-partial` runs with the layout check on (106 steps, 0 differing pixels, 0 mismatches); a scripted workbench snapshot session (popups, tool windows, typing, the terminal) with no mismatch. The workbench has no pixel-exact partial verifier of its own, so culling there rests on the kit's and editor's.
- **Not done:**
  - **Hitches in Chris's earlier trace:** `run_git` at 2–137 ms (58 times) and `run_runs` at 240 ms. A temp clone with 210 changed files didn't reproduce them.
  - **A highlight cache across pulls:** each single-row pull costs 60–90 µs, but semantic rows shifting on edits make its key risky.
  - **The first frame after idle:** it waits about 23 ms for a swapchain image (the display ramping up).
- **Revisit:** if a widget's size goes stale, look for a size changed without `get_mut`.

### D-367 · Scroll frames: scopes walked down, per-frame system calls gone, highlighted rows cached
- **What (Chris: "can you see any further opportunities?", then "get fired in"):** a profile of scrolling on D-366's build, and the three things it pointed at.
- **Live numbers D-366 lacked** (screen unlocked; scroll 24 px a frame, the 12,431-line file): paint 1.17 → 0.84 ms, frame CPU mean 2.05 → 1.81 ms, p99 3.50 → 3.01. Caret moves and edits are still unmeasured: the bench windows opened in the background without keyboard focus, and I didn't take it.
- **Sticky headers (about 20% of a scroll frame's active time):** `scopes_at` climbed from the line's node to the root by `Node::parent()`, which tree-sitter answers by searching from the root each time, so the climb cost the depth squared, and `sticky()` runs up to three times a frame. It now walks down from the root with `child_with_descendant`. Measured live: scroll frame CPU mean 1.81 → 1.30 ms, paint 0.84 → 0.57 ms, `sticky` 27 samples → 7.
- **Per-frame housekeeping:** `OXIDE_TRACE_STEPS` (new) prints each `will_draw`/`wake` step's mean and worst time every 600 frames; the rest of `will_draw` is now timed too. It showed, of about 0.25 ms a frame:
  - `run_terminal` 0.082 ms: with a terminal open, each shell was asked on every frame whether it runs a command (a system call), though the comment said "never polled". Now on output, and at most every 250 ms otherwise.
  - 0.042 ms before the timed steps: every frame, each open tab's path was checked on disk (`is_file`) for the chat's `@` lookup. Now only when the tabs or the active one change; a file deleted while open stays in that list until then.
- **Highlighted rows cached:** a row's styles were worked out again each time it was repainted (60–90 µs a row: the rows under sticky headers on every scroll frame; the minimap and the editor each asking for the same lines). `Styles` now keeps them per state: parses adopted, semantic token sets, edits applied (a new counter, bumped where edits reach the tree and tokens) and the theme's generation. Those are the only places that state changes (`DocSyntax::edited` and `parsed` are its only writers).
- **Looked at, not changed:** the instance upload (13% in the first profile) sends only what's drawn; after culling it fell to 7 samples of about 125, most of it the minimap, which repaints whole each scroll frame.
- **Verified:** workspace tests with `OXIDE_VERIFY_LAYOUT=panic`; the three `--verify-partial` runs clean; a snapshot of typing `/*` at the top of a file (every line below turns comment-coloured once the parse lands: the cache goes with the edit and the parse).
- **Not measured:** the terminal, open-files and cache changes live. The display slept (or the windows were covered) before I could: 11–13 frames presented in 6 s, nothing painted. The step trace's "after" figures were taken in that state and aren't used here.
- **Seen, not fixed:** three times in a 10 s scroll the display took about 21 ms to hand over the next drawable (`acquiring a swapchain image`), each dropping two or three frames. It's outside our frame work; the cause is unknown (the window was in the background).

### D-368 · Subagents in the chat; the IDE's Preview tools for agents; the sparkle; changes-list fixes
- **What (Chris):**
  - "make the AI agents panel icon a sparkle, rather than a chat icon";
  - "support for subagents in the chat dialog";
  - "a skill to control the Preview panel from within the agent";
  - in the Changes sidebar, "for new files, no point in adding the −0";
  - "we can scroll on the x axis in changes … make sure that we can scroll the list far enough to reveal the full item + the LOC changes".
- **Icon:** a four-point sparkle with a small one beside it, in the stripe icons' outline style (`toolWindowAgents.svg`; it's also the custom agent's icon and the subagent line's).
- **Subagents:** before this, a subagent's messages streamed into the main reply and its tool calls into the log's flow, mixed with the main agent's.
  - **Two ways were possible.** One is ACP's subagent RFD: declare `subagents`, and each subagent becomes a child session announced by `subagent_update`, its launch call replaced by linked messages. The other is what the Claude Code adapter already does without that capability: it stamps each update a subagent makes with the launch call's id (`_meta.claudeCode.parentToolUseId`) and names each call's tool (`toolName`). I took the second, much smaller: the RFD form is still unstable and its routing in the adapter is involved.
  - **Platform side:** `oxide-acp` passes each update's `_meta` on (`AcpEvent::Update::meta`), and the agent contribution reads it (`AgentContribution::subagents`), so the platform names no agent. `Log::children` holds each subagent's entries by launch id, and `apply_patch` finds a call wherever it is.
  - **Drawing:** the launch is drawn as a subagent: the sparkle, the kind (`subagent_type`, capitalised), the description, a summary of its work, what it's doing while it runs, then on opening its steps, messages and report. Rows' signatures include their subagents' work and folds.
  - **Changes:** subagents' edits reach the Changes sidebar.
  - Other agents get it when they say how, through their contribution.
- **Preview "skill": an MCP server served over ACP, not a skill file.** Claude Code's skills are files the agent reads; they can't act on the IDE. The adapter takes MCP servers that the client serves over the ACP connection itself (`mcpCapabilities.acp`, `mcp/message`, MCP 2026-07-28), so OxIDE answers the agent's tool calls directly: no process, port or file. `oxide-acp`:
  - offers the servers set with `set_mcp_servers` in `session/new`, `load` and `fork`, to agents that say they take them;
  - decodes `mcp/message` (`AcpEvent::McpRequest`);
  - answers with `respond_mcp`.

  `agent_tools.rs` describes the `oxide` server and its five tools. `server/discover` carries instructions saying when to use them, which is the skill part. `preview_show` and `preview_refresh` answer once the build is done, with its error if it failed, so an agent can edit, preview and read errors in one loop while you watch the preview update. The pane keeps its state and a generation (`PaneState`, `PreviewStatus`).
- **Changes sidebar:** a new file's −0 column is left empty, so the columns still line up; this applies in the session list and the worktree list. In `TreeView`, a row with details now counts the details' width in how far the rows scroll sideways, so a long name scrolls clear of them. The test fails without the fix: the name ended at x=212 under counts starting at 143.
- **Verified:**
  - tests for subagent routing and drawing (folded, then open), the panel's status and commands, the scroll past the details, MCP request and `_meta` decoding, and the server's description;
  - workspace tests with `OXIDE_VERIFY_LAYOUT=panic`, clippy, the profile boundary (it caught a `CARGO_PKG_VERSION`), and the three `--verify-partial` runs clean;
  - a snapshot of the stripe with the sparkle (enlarged once to match the bell).
- **Not verified:** a real Claude Code session using subagents or the Preview tools. I didn't run one, since it uses Chris's account. The adapter's protocol was read from its source (0.112.0). The server answers `server/discover` with `supportedVersions`, `capabilities` and `_meta`'s `serverInfo` as MCP 2026-07-28 has it, untested against Claude Code. Also untested: subagents in a replayed (loaded) session, and nested subagents (handled the same way, by their launch id, but not exercised).

### D-369 · Tab drags stop flickering; a UI kitchen sink
- **What (Chris):** a screen recording of dragging a tab, and "fix the tab bug shown"; then "create a UI kitchen sink, which is just a storybook-like applet to show all of the reusable UI elements".
- **The bug:** in the recording (frames at 2 fps), the drop slot swapped back and forth either side of a tab on alternate frames while the pointer barely moved. `slot_at` measured each tab at its resting place (`layout`, the dragged tab still taking its room). While dragging, though, the dragged tab takes no room and the slot does, so every tab after the dragged one is drawn somewhere else. Moving the slot changed where the tabs were drawn but not where they were measured, so the next frame's answer flipped it back. Now `slot_for` measures each tab where the shown slot puts it (packed without the dragged tab, those after the slot past its width), with D-358's quarter rule unchanged. A move holds only if the new slot, measured with the tabs where it would put them, gives itself again. That way the slot can't oscillate even when a narrow dragged tab passes a wide one. Test: a pointer swept right and back across four tabs of unlike widths; the slot only follows the pointer's way, and asking twice at one point gives the same answer. It fails on the old code. D-358's test is rewritten for the drawn positions.
- **Kitchen sink:** an example of `oxide-ui` (`cargo run --release -p oxide-ui --example kitchen-sink`). It lives beside the widgets and needs nothing else, so it's not a product crate or a spike. It has 19 stories, a live Dark/Light switch (`theme::set_current`, `WidgetTree::theme_changed`) and an event log. `--story`, `--light` and `--snapshot` are for checking a story headless. The tab story's bars reorder on drag, so the fix can be tried there. Sample files are of types the platform has icons for (JSON, TOML, YAML, Markdown, text): language icons come from language crates.
- **Verified:** tests (the sweep, the rewritten quarter test); snapshots of every story, and of Light; workspace tests, clippy (examples included) and the three `--verify-partial` runs clean. **Not verified:** a live drag in the kitchen sink or OxIDE after the fix. Snapshots can't drag, so the fix rests on the sweep test.

### D-370 · XML, and JavaScript, JSX, TypeScript and TSX
- **What (Chris):** "basic XML and TS, TSX, JS and JSX support". Chris chose (user) editing plus the language server when it's installed (no profile, no npm run configurations yet), and one crate for the four JS/TS languages.
- **`oxide-lang-xml`:** tree-sitter-xml 0.7 with its query adapted. The built-in entities pattern moves before the general one, CDATA delimiters become punctuation, and values' quotes keep the value's colour (IntelliJ's way; upstream captured them as punctuation). Elements fold, give sticky headers, and are symbols labelled by their start tag. Comments are `<!-- -->`. XML formats open as XML, from SVG and XSLT to property lists, interface files and project files. No server: lemminx is Java.
- **`oxide-lang-typescript`:** tree-sitter-javascript 0.25 (JS with JSX) and tree-sitter-typescript 0.23.2 (TS, TSX). Upstream's queries put `(identifier) @variable` first, which under OxIDE's first-match rule would make every identifier a plain variable. They're curated into `javascript.scm` (literals, keywords, definitions, calls, builtins, constants, properties, then identifiers), `jsx.scm` (tags, components as types, attributes, brackets as tags), `typescript.scm` (declarations' names, types, type parameters, decorators, signatures, TS keywords) and `javascript-params.scm`. The last is JS only: TypeScript's grammar wraps parameters in `required_parameter`, and the pattern is impossible there, which its query compiler caught. Each grammar gets them in first-match order. Structure: declarations, signatures, fields and top-level variables are symbols; a function body's variables are locals.
- **The server, and a surprise:** npm's `typescript` is now 7.0, the native port, which has no `tsserver.js`. `typescript-language-server` refuses to initialise against it ("provides no tsserver.js"), and OxIDE then showed "Starting typescript-language-server…" for ever. So:
  - TypeScript 7's `tsc` is a language server itself (`--lsp --stdio`). A new platform hook, `LanguageServer::launch_for` (the program and arguments for a root, before `program_for`), lets the language run the project's own TypeScript 7 when `node_modules/typescript` says 7 or later.
  - Otherwise it runs `typescript-language-server --stdio` from the project's `node_modules/.bin` (`program_for`, walking up) or wherever it's installed (PATH, Volta, Bun, npm-global and the agents' folders). `npx_package` is `None`: OxIDE never installs it.
  - A refused `initialize` is now `LspEvent::InitializeFailed`: the server shows as failed with the reason, not "Starting…".
- **Verified:**
  - tests: queries load for all three grammars; roles coloured in TS (keyword, type, method, builtin type, function, parameter, constant, string); JSX in JS and TSX (tag, attribute, component, function); Structure and locals; XML tags, attributes and values; element symbols; finding the server in `node_modules`; TypeScript 7 serving itself and 5 not;
  - snapshots of a temp project with `.tsx`, `.ts`, `.js` and `.xml` files, coloured as intended (an invalid XML sample showed its parse error, correctly);
  - the servers live in temp projects, installed there only: TypeScript 7.0.2's `tsc --lsp` and `typescript-language-server` with TypeScript 5.9.3 each reported a type error (the underline, "1 problem", the error stripe);
  - workspace tests, clippy and the profile boundary (it caught a `std::process` in a test) are clean.
- **Not done:**
  - their own file icons (the platform's script and XML icons serve);
  - injections (CSS, HTML or GraphQL in tagged templates, JSDoc, regex);
  - JS/TS run configurations and a Node/npm profile;
  - debugging.

### D-371 · TypeScript 7 and before, both served, wherever they're installed
- **What (Chris):** "Supporting 7 is of paramount importance. We need to add support for both 7 and < 7." D-370 handled both only in one case: TypeScript in the project, with `node` on PATH.
- **Found:** TypeScript 7's `bin/tsc` is a Node script (`#!/usr/bin/env node`) that runs a native binary from a per-platform package (`@typescript/typescript-<os>-<arch>/lib/tsc`). From the Dock or Finder, PATH rarely has nvm's `node`, so D-370's server wouldn't start there. The binary runs fine on its own (`env -i PATH=/usr/bin:/bin …/tsc --version`).
- **Now** (`oxide-lang-typescript/src/server.rs`, files only):
  - **TypeScript 7+** serves itself with `--lsp --stdio`, run from its platform package's binary (hoisted beside it, or inside it); `bin/<tsc>` only if that's missing. The preview package `@typescript/native-preview` (`tsgo`) counts too.
  - **TypeScript 6 and before** go through `typescript-language-server` (project's `node_modules/.bin`, else wherever it's installed), which drives their `tsserver`.
  - **Which:** the project's TypeScript decides (nearest `node_modules` at or above the root), so a project pinned to 5 gets the older server even with a global 7. Without one in the project, a global install decides: its `tsc` or `tsgo`, found where programs are looked for and followed through links back to its package (npm's and nvm's `lib/node_modules`, Homebrew; Volta's shims to its image folder). Else `typescript-language-server`.
- **LSP fix:** `shutdown` and `exit` went out with `"params": null`; TypeScript 7 answers that with an error (`expected no params, got null`). Both are now sent without `params`, as LSP's `void` means.
- **Boundary rule:** `"tsc"` is forbidden in language crates (build tools belong to profiles). It's allowed in `server.rs` alone, which only finds TypeScript 7's language server by its files, as D-331 allowed `swift`. `ALLOWED_IN_LANGUAGES` in `profile_boundary.rs` names the file and the word.
- **Verified:**
  - tests on fake installs: the project's 7 by its native binary, its script without the platform package, the project's 5 winning over a global 7, the preview package, a global 7 through an npm-style link, a global 5 and none, Volta's image, `typescript-language-server` in `node_modules`;
  - live, with real installs in temp folders and `env -i HOME=<empty> PATH=/usr/bin:/bin` (no `node`), each reporting the type error ("Type 'string' is not assignable to type 'number'."): the project's TypeScript 7.0.2; a global TypeScript 7 (installed into a temp prefix) for a project without one; and the project's TypeScript 5.9.3 through `typescript-language-server` (that one with `node` on PATH, which the older server needs). No errors in the TypeScript 7 traces after the `params` fix.
  - workspace tests, clippy and the boundary test are clean.
- **Not covered:**
  - Yarn Plug'n'Play (no `node_modules`);
  - Windows and Linux layouts, written for but not run;
  - the older server without `node` on PATH (it's a Node program).

### D-372 · JavaScript engines (Node, Bun, Deno) and test runners (Jest, Vitest, node:test, bun:test)
- **What (Chris):** "for the TS profile we need to allow user to be able to select their JS engine (Node, Bun, Deno) and we should support Jest, node:test, Vitest, and bun:test."
- **Where:** a new profile, `oxide-profile-typescript`, owns the project-level choice. The language crate's `run.rs` (ADR 0011: run configuration templates live with the language) owns the run configurations and test reading, the only place a language crate may run tools. The setting reaches it through the server configuration hook, as Swift's toolchain does; the hook runs on settings changes and profile activation, for the declared server, running or not.
- **The engine:**
  - per project: Automatic (Deno by `deno.json`/`deno.lock`, Bun by `bun.lock`/`bunfig.toml`, else Node), Node, Bun or Deno;
  - per configuration: its own Runtime field, default "Project default".
  - Programs come from the project's `node_modules/.bin` first (Deno and Bun come as npm packages too), then the usual folders and `~/.bun/bin`, `~/.deno/bin` and Volta's.
- **Run configurations:** JavaScript File, Package Script (detected from scripts and tasks; package manager by lockfile on Node) and JavaScript Tests.
- **Tests, measured against the real tools first** (Jest 30.5, Vitest 5.1, Node 24.14, Bun 1.4.5, Deno 2.9.6 in temp folders):
  - **Reporters:** Jest and Vitest have reporter APIs, and Node has `--test-reporter`. So OxIDE ships three small reporters (`src/reporters/`, about 30 lines each) that stream `##oxide-test {json}` lines: started, then passed, failed (with the error) or skipped, named by file and `describe` path. IntelliJ does the same. They worked as written on all three, and Jest's and Vitest's also under Bun and Deno.
  - **JUnit:** Bun has no reporter hook and, off a terminal, prints only failures (to stderr), but writes JUnit to `/dev/stdout`. Deno's `deno test` does the same for `node:test` files. Those are read from JUnit when the run ends.
  - **Two traps found:** Jest's `--reporters` takes every argument after it, so it goes last. Deno puts a `describe`'s tests in JUnit under `ext:deno_node/testing.ts`, so they're given the file that ran.
  - Tests are named `file::describe::test`, which makes the tree, Rerun Failed and the gutter's ✓/✗ agree.
- **The gutter's ▶:** a scanner over `describe`/`it`/`test` calls with literal names, nested by braces, skipping comments, strings and templates. It covers modifiers and `each` tables, and skips dynamic names. It runs in test files: by name, folder, or a test import.
- **Verified:**
  - 18 new tests: the reporters' lines, Bun's and Deno's JUnit (recorded), each runner on each engine's command, Automatic's choices, scripts by lockfile and their detection, the scanner, test files, the profile's detection and project root.
  - Live in OxIDE: the profile active, `npm run start` detected, the ▶ on every `describe`/`it`, and from the caret (Run Context Configuration) Vitest on Node, `node:test` on Node, `bun:test`, Jest on Node, and Vitest on Deno, each with its tree and gutter results. The Deno run had a test that fails unless `typeof Deno` is defined; it passed.
  - Workspace tests, clippy and the boundary test are clean.
- **Not verified:**
  - **The ▶'s Run menu by click:** snapshots' clicks don't open it, for Rust's ▶ too (a snapshot limit); the keyboard route runs the same configurations.
  - **The Settings page and the dialog's Runtime field by hand**, and the project setting overriding Automatic live (its hand-off is the one Swift uses).
  - **Other combinations:** Jest on Bun from OxIDE (only from a shell) and `node:test` on Deno from OxIDE (its JUnit only).
- **Not done:**
  - debugging (Node's inspector, Bun's, Deno's);
  - coverage;
  - a package.json scripts tool window;
  - Yarn PnP;
  - watch mode;
  - Deno's own `Deno.test` (not asked; `deno test` runs it, but its ▶ isn't found).

### D-373 · Spike: grammars as WASM plugins cost about 2× when opening a file, almost nothing when typing
- **Why (Chris):** "I am wondering, in fact, if language support should also be through plugins too. Would that have a significant drop in performance?" A language's data (queries, scopes, icons, a server's command) and its rarely run code (finding programs, building commands, reading test output) would cost nothing measurable as a plugin (D-043: 1.5 µs a call). The one hot path a plugin language would own is its tree-sitter grammar, so that was measured.
- **Spike:** `spikes/grammar-wasm-spike` (its own workspace; the `wasm` feature would otherwise reach the product's tree-sitter). It ran tree-sitter-rust 0.24.2 and tree-sitter-typescript 0.23.2, native against compiled to WASM (`tree-sitter build --wasm`) and loaded through tree-sitter 0.27's `wasm` feature (wasmtime 48, Zed's way). The test files were six real files of 150 to 39,000 lines (OxIDE's Rust; TypeScript `.d.ts` files up to `lib.dom.d.ts`), checked to give identical trees and captures. Two runs, M4 Max:
  - **Opening a file (full parse):** WASM is **1.7–2.4× slower**. That's 2.9 → 5 ms for 1,400 lines of Rust, 28 → 48–51 ms for 12,700, and 35 → 78–84 ms for 39,000 lines of TypeScript. TypeScript suffers a little more than Rust.
  - **Typing (reparse after a one-character edit):** **1.0–1.4×**, at most 0.17 ms for Rust and 0.55 ms for the 39k-line file. The worst case was 1.8× (0.73 → 1.28 ms) on a type-heavy `.d.ts`.
  - **Highlight queries:** identical. The query engine is native either way, and a WASM grammar's trees are ordinary trees.
  - **Loading a grammar:** 18–32 ms each (compiling 1.1–1.4 MB of WASM), against nothing for native. Grammars already load lazily on first use (`Entry::get`), so that's a one-off per language.
- **What it would mean for OxIDE:**
  - Typing is unaffected: reparses run on the syntax thread and stay well under a frame.
  - Opening: D-209 parses files up to 5,000 lines on the UI thread when that fits in 16 ms. At WASM speed, roughly 4,000–5,000-line files would miss that and get their colours a frame or two later, from the syntax thread. Larger files already parse there and would take about twice as long to colour.
  - Each language's first file pays about 20–30 ms to compile its grammar, unless compiled modules are cached on disk, which wasmtime supports but tree-sitter's API doesn't expose.
- **Conclusion:** the performance cost of language plugins is real but small, and confined to opening files. It isn't a reason against plugins. The harder questions are D-043's sandbox (languages need read-only project files and starting programs), UI contributions (the component API, D-061), and the API surface. For an ADR (Chris decides): built-in languages could compile natively against the same API that third-party WASM plugins use.
- **Not measured:** memory, and on-disk caching of compiled grammars. The CLI downloaded a WASI SDK and wasm-opt into `~/.cache/tree-sitter` to build the grammars.

### D-374 · The plugin findings kept as a document
- **What (Chris):** "Place these findings in a document, that we can revisit." Chris chose the repository (user).
- [`plugins-and-languages.md`](plugins-and-languages.md) collects D-043's plugin-call measurements and D-373's grammar spike. It sets out what a language contributes and what each part would cost as a plugin, the harder questions (sandbox and capabilities, native integrations, UI, API surface), options A–D with a suggested path for C (one API, built-ins compiled natively, third parties as WASM), open questions, and how to reproduce the numbers. It's background for the ADR still to be written; the decision itself is Chris's.

### D-375 · A macOS app for the alpha: OxIDE.app, signed, notarized, in a DMG
- **What (Chris):** "time to get an alpha build in people's hands. I need to build this into a macos application." Chris chose these (user):
  - bundle ID `com.childishforces.OxIDE`;
  - Apple Silicon only, macOS 14 or later;
  - version 0.1.0;
  - the Icon Composer icon (`packaging/macos/OxideLogo.icon`);
  - notarization through the keychain profile `oxide-notary`.
- **`tools/make-app.sh [--build N] [--no-notarize]`:**
  1. builds `oxide` for `aarch64-apple-darwin` with `MACOSX_DEPLOYMENT_TARGET=14.0`, in its own `target/app` so the development build isn't rebuilt;
  2. compiles the icon with `actool` (`Assets.car` plus an `.icns` fallback);
  3. assembles `dist/OxIDE.app` (`packaging/macos/Info.plist`, version from `Cargo.toml`, the binary stripped of symbols);
  4. signs with the keychain's Developer ID Application certificate, with the hardened runtime and a timestamp;
  5. notarizes and staples the app;
  6. makes `dist/OxIDE-<version>.dmg` (the app, an Applications link, `Read Me.txt` from `README-alpha.txt`), then signs, notarizes and staples it;
  7. checks both with `spctl`.

  The workspace version is now 0.1.0. `dist/` is ignored by git.
- **Opening as an app** (`oxide-app`):
  - an app opened from the Dock or the Finder (inside a bundle, or with `/` as its folder) and given no folder reopens the most recent project still on disk;
  - with none, it shows a folder sheet over a stand-in window, and quits if that's cancelled;
  - the stand-in folder isn't remembered as a recent project.
- **File ▸ Open… (`ide.openProject`):** a folder sheet (`oxide_ui::choose_folder`, an `NSOpenPanel` sheet: a modal panel before winit's event loop would clash over `NSApp`). The chosen folder opens in a new instance (`oxide_ui::open_instance`: `open -n <bundle> --args <folder>`, or the executable itself outside a bundle), as the CLI does today. A window that only asked for a project closes once another opens.
- **`PATH`:** the Dock gives an app `/usr/bin:/bin:/usr/sbin:/sbin`, so rustup's, Homebrew's and nvm's programs wouldn't be found. Asking the login shell takes about 0.5 s (measured: 0.47–0.51 s with Chris's zsh), too long for startup. So `oxide-app/src/shell_path.rs` builds `PATH` from three sources:
  - the login shell's `PATH` as saved at the last launch (`shell-path` in the data folder);
  - `/etc/paths(.d)` and the usual install folders (Homebrew, `~/.cargo/bin`, `~/.local/bin`, Bun, Deno, Volta, swiftly, pnpm);
  - the inherited `PATH`.

  It sets this first thing in `main`, while there's one thread. A thread then asks `$SHELL -l -i` again (5 s limit) for next time.
- **Not bundled:** language servers, debug adapters, Git and toolchains are found on the tester's machine, as in development. There's no auto-update yet. The read-me says so.
- **Revisit:** before a wider release:
  - a universal (Intel) build if testers need one;
  - Sparkle-style updates;
  - opening a folder in the same window rather than a new instance;
  - a first launch's tools missing until the shell answers (the usual folders cover rustup, Homebrew and nvm).

### D-376 · A welcome screen: recent projects, New Project, Open, Clone Repository, Close Project
- **Why (Chris):** "We should have a welcome screen with recent projects, etc." Chris chose (user):
  - reopen the last project by default, with a setting;
  - the welcome screen offers Open…, Clone Repository… and New Project…;
  - File ▸ Close Project goes back to the welcome screen.
- **The window** (`oxide-workbench/src/welcome/`, `oxide --welcome`), as IntelliJ's:
  - the app's name and version on the left;
  - a search field (it filters by name or folder; ↑, ↓ and Enter work the list), and New Project, Open and Clone Repository buttons;
  - the recent projects, each with:
    - an icon of its initials, on one of six theme colours (`welcome.project_icon_*`) chosen from its name;
    - its name and folder (`~` for home);
    - folders that are gone dimmed, with "Not found";
  - a double-click or Enter opens a project; a right-click offers Open, Show in Finder, Copy Path and Remove from Recent Projects (`state::forget`).
  - Opening a project starts its window (another instance, D-375) and quits the welcome screen.
- **When it shows:**
  - the app is opened from the Dock or the Finder with no folder, and either:
    - Appearance & Behavior ▸ System Settings' "Reopen last project on startup" (`system.reopen_last_project`, on by default) is off, or
    - no recent project is still on disk;
  - after File ▸ Close Project, which saves as quitting does, starts `oxide --welcome` and quits.

  This replaces D-375's stand-in window that asked for a folder at once.
- **New Project…** (also in a project's File menu; what it makes opens in a new window):
  - a template, a name, a location (beside the most recent project by default, with Choose…) and "Create Git repository" (`git init`, on by default);
  - Create is disabled while the name is empty or the folder exists and isn't empty;
  - templates are a new language contribution (`ProjectTemplate`), only files written into the folder, with no tools run:
    - **Empty project** (the platform's);
    - Rust: Binary and Library (what `cargo new` writes);
    - TypeScript Application (`package.json`, `tsconfig.json`, `src/index.ts`; Node 23.6+ runs it directly) and JavaScript Application;
    - Swift: Executable and Library packages (Swift Testing tests).
  - Templates are the language's rather than a profile's: no profile is active before a project exists, and like run configuration templates (ADR 0011) they're how a program in the language starts.
- **Clone Repository…:**
  - a URL, and a directory that follows the URL (`~/Development/<repository>`) until edited;
  - `oxide_git::cli::clone` runs `git clone --progress` on a thread, and its progress lines show in the dialog (at most about 10 wakes a second);
  - Cancel kills git and removes the partial folder; a failure shows git's `fatal:` lines in red;
  - credentials come from git's own helper, and git never prompts (ADR 0007).
- **Measured, verified:**
  - snapshots of the dark and light themes, the search filter, a missing project, and both dialogs;
  - `OXIDE_VERIFY_LAYOUT=1` reported no mismatches;
  - unit tests:
    - the list (filtering, removing, selection, opening);
    - initials;
    - creating from a template (with `git init`), and folder and name checks;
    - cloning a local repository, and a bad URL's error;
    - each language's package names and valid JSON.

  Not verified: clicking through the live app, the folder sheets (they need a window), and cloning over the network.
- **Revisit:**
  - opening a project in the same process instead of a new instance (the welcome window would close in place);
  - focusing a project that's already open in another window, rather than opening it twice;
  - a sidebar of pages (Customize, Plugins) once there's more than projects;
  - TypeScript 7's `@typescript/native-preview` in the template once it's released as `typescript`.

### D-377 · Alert sounds for events
- **Why (Chris):** "please allow configuration of alert sounds for events. Like for one, I'd like the iMessage ping to happen when Agent finishes its queue."
- **Settings, Appearance & Behavior ▸ Sounds:** one sound for each event, chosen from the system's sounds (None by default for all, so testers aren't surprised). The events:
  - an AI agent finished its queue: a turn ended, not stopped by the user, with nothing queued after it; a failed turn counts too;
  - an AI agent needs input: a permission request or a question;
  - a run finished (exit code 0) or failed (any other code); a run stopped by the user is silent;
  - tests passed or failed (any failure, or a non-zero exit);
  - the debugger stopped at a breakpoint or an exception (not a step, a pause, entry or goto).

  Under Options: Volume (70% by default), and "Only while OxIDE is in the background".
- **The sounds** (`oxide_ui::system_sounds`, macOS), found on disk when the page opens:
  - macOS's alert sounds (`/System/Library/Sounds`);
  - **Messages: Received** (the iMessage ping, ToneLibrary's `ReceivedMessage.caf`) and Messages: Sent;
  - the alert tones (Modern, Encore and Classic);
  - the user's own (`~/Library/Sounds`).

  A setting whose file is gone shows as missing (computed choices, D-331). Choosing a sound in the Settings draft plays it once, as a preview.
- **Playing:** `oxide_ui::play_sound` through `NSSound` (objc2-app-kit's `NSSound` feature; no new dependency), each file kept once loaded. A sound already playing restarts. Off macOS there are no sounds yet: an empty list, and a no-op.
- **How events reach it:**
  - agents, runs, tests and the debugger call `sounds::event(..)` (a UI-thread queue, each event once until played);
  - the workbench plays the first event that has a sound, from `will_draw` and at the end of `wake`;
  - a hidden window's frames still run at 10 Hz, so a background agent's sound plays.
- **Verified:**
  - unit tests: the queue, the settings' defaults, and the system list including Messages: Received loading through `NSSound` at volume 0;
  - a snapshot of the Sounds page.

  Not heard: no live run checked the sounds by ear.
- **Revisit:**
  - sounds on Windows and Linux;
  - more events (a build ending, Git push or pull, a language server crashing);
  - per-agent or per-configuration sounds.

### D-378 · The plugin API (ADR 0018); milestone 1: language packs with WASM grammars
- **Why (Chris):** "work on the plugin API next please." Chris chose (user), each the recommended option:
  - option C: one language API, two loaders;
  - v1 is language packs plus inspections and actions;
  - OxIDE asks once per plugin before running a program it names;
  - plugins live in a folder, managed in Settings ▸ Plugins and installed from disk.

  See [ADR 0018](adr/0018-plugin-api.md).
- **Milestones**, each committed:
  1. WASM grammars and language packs (this entry);
  2. language servers behind the trust prompt;
  3. the code host: inspections and actions;
  4. Settings ▸ Plugins, Install from Disk, and an authoring guide.
- **M1, WASM grammars in `oxide-syntax`:**
  - tree-sitter's `wasm` feature is on; `load_wasm_language(name, bytes)` loads a grammar on one shared engine;
  - every parser comes from `wasm::parser_for`, which gives it a `WasmStore` for a WASM language (the four places that made parsers now share it);
  - measured on the Zig grammar (692 KB): loading takes 18 ms once per run; a parser with its store takes 3.9 ms, paid once per open file of a plugin language;
  - a language loaded once parses on any thread, each parser with its own store.
- **Neovim-style queries** (most published queries are; `oxide_syntax::neovim`):
  - `Grammar::with_last_pattern_wins()`: Neovim lets the last pattern that captures a node win; tree-sitter and OxIDE's built-ins let the first;
  - `#lua-match?` becomes `#match?` with an equivalent regex (character classes, escapes, lazy `-`), since tree-sitter would otherwise ignore the predicate and match everything;
  - captures that aren't colours are skipped for every grammar: `@spell`, `@nospell`, `@conceal`, `@_private`. Without that, `(comment) @comment @spell` left comments uncoloured under last-wins.
  - A manifest opts in with `query_style = "neovim"`.
- **`oxide-plugins`** (a platform crate, in the boundary test):
  - `plugin.toml` (`Manifest`, unknown keys are errors);
  - `discover` searches the data folder's `plugins/` and `OXIDE_PLUGIN_PATH` (for developing a plugin without installing it); a broken manifest is listed with its error;
  - `State` (`plugins.json`) holds the plugins turned off;
  - `PluginLanguage` implements `Language`: grammar, queries, scopes, folds, symbols, doc comments, comment syntax, file icon.
  - The language API's strings are `&'static str`, so a plugin's are kept for the run (`leak`, each text once); plugins load once at startup in v1.
  - `GrammarContribution::make` is now a shared closure (`GrammarMaker`), so a plugin's grammar can close over its folder. The 13 built-in grammars are wrapped in `Arc::new`.
- **Example:** `plugins/lang-zig`:
  - tree-sitter-zig 1.1.2's grammar compiled with `tree-sitter build --wasm`, and its upstream queries, unmodified (MIT, `queries/LICENSE`);
  - an icon of our own; `zls` named as its server (started from M2, after the trust prompt).
  - Snapshot: a Zig file highlights as upstream intends, with its icon in the tab and tree and its symbols in breadcrumbs.
- **Costs:**
  - the workspace MSRV rises from 1.92 to 1.97 (wasmtime 48, from tree-sitter's `wasm` feature; the plugin host will use the same copy);
  - the release binary grew from 51.2 to 62.6 MB (wasmtime and Cranelift);
  - a full build takes about 1.5 minutes longer.
- **Tests:**
  - the manifest (reads; mistakes are errors);
  - a WASM grammar parsing on two threads;
  - the Zig pack's highlighting: keywords, functions, `@import`, doc comments, Neovim precedence (`i32` as `type.builtin`) and symbols;
  - disabled and broken plugins;
  - Lua patterns into regexes.

### D-379 · Plugin API milestone 2: a plugin's language server runs only once the user allows it
- **What (ADR 0018 §6, Chris's "ask once per plugin"):** `LanguageServer` has a new `consent: Option<Consent>` (who asks, and the key the answer is kept by). Built-in languages give `None`. A plugin's server gives "The <name> plugin" and `<id>@<version>`.
- **Asking** (`Analysis::server_for`):
  - a server that needs consent and has no answer for its command line is held: the document waits, as it does for any server not yet started;
  - the workbench shows a modal question: "Allow the Zig plugin to run a program?", the command line, where the program was found, and that it runs with the user's permissions;
  - Allow is the default button, Don't Allow the cancel (Escape);
  - a program that isn't installed isn't asked about: it's "not found", as a built-in's is.
- **Answers** are kept in the data folder's `consent.json` by key, with the command line. A new plugin version or another command asks again. Denied servers show "not allowed" in Language Services. The answers are cached for the run, so `will_draw` doesn't read the file each frame. `consent::forget` (for Settings ▸ Plugins, M4) clears a plugin's.
- **Plugins' servers:** the manifest's `[language.server]` (command, arguments, settings and initialization options from TOML tables) becomes a `LanguageServer`:
  - rooted by `repository_root`;
  - standard semantic tokens.
- **Verified:**
  - unit tests: answers by key and command; the Zig pack's server and consent key;
  - snapshots:
    - the question on opening a Zig file;
    - Allow: zls ran, with inlay hints, semantic colours and a green status, and the answer was saved;
    - Don't Allow (Escape): saved as denied, and no zls process.

### D-380 · Plugin API milestone 3: inspections and actions in a WebAssembly component
- **The interface:** `wit/oxide-plugin.wit` is now `oxide:plugin@1.0.0` (ADR 0018 §4). Its world `plugin` imports `host.log`, and exports:
  - `inspect(inspection, path, text) -> list<problem>` (byte ranges, severity, message);
  - `run-action(action, context) -> result<action-result, string>` (the file's path, text and selection in; edits and a message out).

  The Phase 0 draft (`inspection`, `@0.1.0`) moved into `spikes/plugin-spike/wit/` with the spike and its example plugin.
- **The host** (`oxide_plugins::host::Code`):
  - wasmtime 48, the copy tree-sitter's `wasm` feature brings (`cargo tree` shows one wasmtime in the app), with the component model on;
  - WASI p2 with no files, network, environment or arguments;
  - one engine and a 10 ms epoch clock thread;
  - each plugin's `Store` is made on its first call, one call at a time;
  - deadlines: 2 s an inspection, 5 s an action; an instance that traps is dropped and the next call makes a new one (D-043);
  - compiled code is cached in the data folder's `plugin-cache/`, keyed by the component's bytes and the engine's compatibility hash;
  - edits and problems outside the text are refused.
- **The workbench's side (`extensions.rs`, no plugin named):**
  - `InspectionContribution` and `ActionContribution`, closures run on worker threads (built-in code could contribute them too);
  - a `Runner` inspects the active file when it opens and after typing pauses for 400 ms (one inspection at a time; it asks for a frame when the pause ends);
  - results apply only to the text version they were made for;
  - inspections' problems go to `Analysis::set_inspected`: shown with a language server's, or alone for a file no server has, in the editor and the Problems view;
  - actions have titles, keys (never a plain key) and a place in the Edit or Code menu, and are enabled only for the files they apply to;
  - an action's edits apply as one undo step (`apply_edits_keeping_caret`), its message shows as a notice, and if the text changed meanwhile nothing is applied.
  - The app passes `oxide_plugins::extensions(&plugins())` to `Workbench::set_extensions`.
- **Weak warnings** show as warnings for now: the editor and the Problems view only show errors and warnings (as Information, they'd be invisible). Revisit with a weak style.
- **Example:** `plugins/text-tools`, Rust with `wit-bindgen` 0.63, built by `build.sh` for `wasm32-wasip2` (80 KB):
  - a `todo` inspection;
  - Sort Lines and Remove Duplicate Lines in the Edit menu;
  - for the tests, `__OXIDE_SPIN__` makes `inspect` loop forever.
- **Measured (M4 Max):**
  - the first call compiled the component in 14.5 ms (no cache); later calls took 3.6 µs;
  - a runaway call was stopped at its 2 s deadline, and the next call worked on a new instance;
  - the release binary is 72.4 MB, from 62.6 at M1 (wasmtime's component model and WASI, about 10 MB).
- **Verified:**
  - unit tests: the runner (new files at once, edits after the pause, other extensions left alone, actions reporting back); the component (TODO ranges, both actions' edits and message, the deadline and recovery);
  - snapshots of a text file:
    - Remove Duplicate Lines then Sort Lines through their actions, the notice counted;
    - the TODO squiggled, in the Problems view and in the status bar's count.
  - Tests compile without the real data folder's cache (`extensions_cached_in(.., None)`). A first version of the test wrote there; that file was removed.

### D-381 · Plugin API milestone 4: Settings ▸ Plugins, Install from Disk, and the authoring guide
- **Settings ▸ Plugins** (`plugins_page.rs`, a page the workbench builds, as the Keymap page; between Editor and Version Control):
  - each plugin: a switch with its name, its version, Show in Finder, and Remove (installed plugins only, after a confirmation);
  - its description, what it contributes ("Zig language, with zls", "1 inspection · 2 actions"), and any manifest error in red;
  - Install from Disk… (a `.oxideplugin` sheet on the Settings window);
  - after a change, "Changes apply when OxIDE restarts." and Restart OxIDE (saves, opens the project in a new instance, quits).
  - The workbench names no plugin system: the app gives it a `PluginManager`; `oxide_plugins::manage::Manager` implements it.
- **Install:** a `.oxideplugin` is a zip of a plugin's folder (`plugin.toml` at the top or in one top folder):
  - unpacked into a staging folder beside the installed plugins;
  - its manifest checked;
  - then it replaces any installed plugin of its id;
  - entries that would leave the folder (`../`) are refused (`enclosed_name`).
  - The `zip` crate is used without default features: deflate only, through flate2's pure-Rust backend (`cargo tree` shows no C library).
- **Remove** deletes the folder and forgets the plugin's consent answers. Switching a plugin off writes `plugins.json`.
- **Guide:** [`plugins.md`](plugins.md) covers the folder, `plugin.toml` (languages, servers, inspections, actions), building a grammar, Neovim-style queries, the component interface with a Rust example, what code may do, and what's not in v1.
- **Verified:**
  - unit tests:
    - the page with a fake manager: switching, Remove after confirming, Install, Restart, and the restart note appearing;
    - installs, flat and in a top folder, replacing an older one;
    - an escaping path refused; a zip without a manifest refused;
    - summaries of the two example plugins;
  - a snapshot of the page with Zig installed and Text Tools on the development path.
- **Not verified:**
  - clicking in the Settings window from a snapshot (scripted clicks reach the main window only);
  - the file sheet;
  - a `.oxideplugin` made with the `zip` command (the tests make theirs with the `zip` crate).

### D-382 · Folder kinds: sources, tests, resources, generated, excluded; Mark Directory as
- **Why (Chris):** "please make sure we have all the special folder types (excluded, etc) for the tree view and that they work in project." Chris chose (user):
  - excluded folders shown and marked, not hidden;
  - Mark Directory as, saved per project.
- **The kinds** (`oxide_ui::tree::FolderKind`), each with IntelliJ's New UI icon:
  - Sources Root (blue);
  - Test Sources Root (green);
  - Resources Root and Test Resources Root (test resources: the resources icon in the test green, a **modified** icon, noted in `icons/README.md`);
  - Generated Sources Root;
  - Excluded (orange).
- **The tree:**
  - `FileTree::scan_rules(root, &ScanRules)` leaves out hidden folders (`.git`, `.hg`, `.svn`, `.idea`) and gives every folder its kind;
  - an excluded folder is listed but not read (`Node::unloaded`); `TreeView` reads it one level at a time when it's expanded (`FileTree::load`), and reads open ones again after a rescan;
  - Expand All doesn't open excluded folders;
  - `scan_with(root, names)` keeps its old meaning (names hidden) for other callers.
- **Where kinds come from** (`oxide-workbench/src/folders.rs`), later winning:
  - **profiles' excluded names** (`target`, `node_modules`, `.build`, `.swiftpm`; bundles stay `*.ext`);
  - **profiles' `folder_kinds`** (`KindOf`: a folder's name and the names beside it, no disk):
    - Rust: `src` and `examples` beside `Cargo.toml` are sources; `tests` and `benches` are tests;
    - Swift: `Sources` and `Tests` beside `Package.swift`;
    - JavaScript/TypeScript: `src` beside `package.json` is sources; `test`, `tests` and `__tests__` are tests;
  - **the user's marks**, by path from the root, kept in the workspace state (`folders`: path → kind or `none`).
- **Excluded means excluded everywhere:** one rule, `oxide_index::is_excluded` (and `in_excluded` for paths inside), now serves search, Find in Files' index, the watcher, Go to File, the run-markers scan and breadcrumbs:
  - a plain name is excluded anywhere;
  - `/a/b` is a folder marked excluded;
  - `!/a/b` keeps a folder in that a name would exclude (Cancel Exclusion on one `target`).
- **Mark Directory as ▸** in the Project view's menu for folders: the other kinds with their icons, then "Unmark as …" (or "Cancel Exclusion"). Marking back to what the profiles say drops the mark. A change reads the folders again, rebuilds search and the index, restarts the watcher, and saves.
- **The kitchen sink's Tree story** has every kind, from a scratch folder, with the excluded one read on expanding.
- **Verified:**
  - unit tests:
    - the tree: kinds from a profile function, hidden, excluded unread then loaded level by level, kept open across a rescan, a mark unmarking;
    - the rules: names anywhere, `/paths`, `!/paths`;
    - folders: rules split, marks over profiles, marks saved and read back;
    - the workbench: marking reaches search's exclusions and the saved state; the menu's rows.
  - snapshots:
    - the kitchen sink's every kind;
    - a scratch copy of `fixtures/axum-service`: `src` sources, `tests` and `benches` tests, `target` excluded;
    - the menu offering Cancel Exclusion on `target`;
    - marks saved in the state applied on reopening.
  - `ui-spike` and `kit-spike --verify-partial`: 0 differing pixels.
  - `editor-spike --verify-partial` stops at its "close it: `*/`" step: the click meant to place the caret misses, so nothing is typed and no rows are recoloured. It fails the same way at 9aa587d, before the plugin and folder work, so it's an older break (to look into).
- **Not verified:** choosing a row in a submenu from a snapshot. Scripted clicks and Enter open and light submenu rows but don't choose them, Mark Directory as and the existing New ▸ alike. The context menu's own tests cover choosing in submenus.

### D-383 · Moving tool windows by dragging, as IntelliJ: milestone 1, stripe buttons
- **Why (Chris):** "Please start the work on being able to reposition panels. i.e. being able to drag terminal to the side, etc. Mimic IntelliJ in this behaviour."
- **Milestones**, each committed:
  1. dragging stripe buttons between the places that exist (Left Top, Left Bottom, Bottom, Right) and reordering within them (this entry);
  2. IntelliJ's other two places, Right Bottom and Bottom Right (a right split and the bottom split side by side), in Move To ▸ too;
  3. dragging a window by its header, with the dock area shown.
- **A click or a drag:**
  - a stripe button now toggles its window when the mouse is let go, not when it's pressed, and only if it hasn't moved 4 px;
  - past that it's a drag (`StripeDrag::Move`, `Drop`, reported to the workbench).
- **While dragging, as IntelliJ's stripes:**
  - the button leaves its place, and a gap the size of a button opens where it would land, the other buttons moving apart;
  - which group is chosen by the pointer:
    - near the left stripe, by height: before the divider is Left Top; from it to the middle of the stripe's free space is Left Bottom; below that is the bottom windows' foot;
    - near the window's right edge is the right stripe, which shows while it holds the gap.
  - The button follows the pointer, and the area the window would dock to is tinted with the accent and outlined (`DockPreview`, an overlay the mouse goes through): the area's own frame when it shows, else that side at about its usual size.
- **Dropping:**
  - moves the window there (`move_tool_window`, D-241; it shows there if it showed) and its button into the gap;
  - the area's windows take the buttons' order;
  - dropped anywhere else, nothing moves.
- **Kept:** the buttons' order per project (`stripes` in the workspace state: ids, left stripe then right), applied after the moved windows (`anchors`) when the project opens.
- **Verified:**
  - a workbench test: a click toggles without a drag; a drag shows the preview; dropping by the right edge moves Project to the right; dropping at the top of the left stripe puts Problems first there; the order saved;
  - snapshots mid-drag of Project held by the right stripe (its gap between two buttons, the right side tinted) and by the left stripe's foot (its gap among the bottom windows, the bottom tinted).

### D-384 · Mermaid diagrams and coloured code blocks in Markdown previews
- **Why (Chris):** "add mermaid diagram support to markdown, as well as specific language code blocks. Ideally I'd like to have something like https://pele.run". pele.run turned out to be a Mermaid-to-SVG library with its own layout, themed by a few flat colour variables, not a Markdown site. Chris chose (user):
  - **merman**, themed like pele: pure Rust, MIT OR Apache-2.0, following mermaid.js 12, used by Zed;
  - **syntax colours** for code blocks.

  Not chosen: language labels with a copy button, fixing code-fence colours in the editor, line numbers.
- **Code blocks:** the Markdown preview now passes the syntax layer's `code_styler` to the doc renderer, so each fenced block is coloured by its language's grammar (Rust, TypeScript, JSON, TOML, YAML, Swift, CSS, XML, plugin languages), as hovers and chat already were.
- **Diagrams, as a language (D-070):**
  - `LanguageContributions::diagrams` (`DiagramContribution { names, render }`) draws a fenced block as SVG in the theme's colours (`DiagramColors`);
  - `oxide-lang-mermaid` contributes `mermaid`/`mmd`, a preview for `.mmd` and `.mermaid` files, and `%%` comments;
  - merman is built with no default features, so its ELK layout (EPL-2.0) is left out: all its diagram types, the SVG output, and the cytoscape layout;
  - it renders through Mermaid's `base` theme with OxIDE's colours, through merman's `resvg_safe` pipeline;
  - the renderer is kept per thread and made again only when the colours change.
- **Theme:** new keys `diagram.node`, `node_border`, `text`, `line`, `group`, `note`, `note_border`, `accent`, in both built-in themes (pele's variables, OxIDE's values); the document's code-block colour is the background. A theme switch renders previews again.
- **Drawing:**
  - `oxide_render::SvgImage` parses the SVG once with the bundled Inter (resvg's `text` feature; fontdb and rustybuzz, pure Rust, no system fonts) and rasterizes to a width, straight-alpha;
  - the doc renderer has a `Diagram` block, on a box like a code block's, centred, as wide as it is or as the column, raster-cached by width and shown as a `Surface` (D-333);
  - a diagram that can't be drawn shows its source with merman's message under it in red;
  - copied text keeps its fenced source; rendered doc comments in the editor show the source as code.
- **Measured (M4 Max):**
  - in a spike, merman laid out a flowchart in 2.0 ms and a sequence diagram in 1.0 ms; resvg rasterized them at 2× in 1.7 ms and 7.3 ms;
  - unchanged blocks keep their raster (D-307), so typing elsewhere in the file redraws no diagram;
  - **the stripped binary grew from 54.1 MB to 78.1 MB** (merman with every diagram type). Fewer diagram types would shrink it.
- **A side effect:** merman turns on serde_json's `preserve_order` feature, and features apply across the workspace. JSON objects now keep their written order everywhere:
  - package.json scripts list in file order, as IntelliJ does (a test updated);
  - a test that matched serialised JSON text now checks keys whatever their order.
- **Verified:**
  - tests:
    - an SVG with text rasterizes;
    - fenced diagram blocks become pictures, failures stay code with the reason, and copied text keeps the source;
    - merman draws flowchart, sequence, class, state, ER, pie and gantt in the given colours, and rejects mistakes;
  - snapshots:
    - Rust and TypeScript blocks coloured in the preview;
    - a flowchart in the dark theme;
    - a sequence diagram and a broken flowchart's message in the light theme;
  - kit-spike `--verify-partial`: 0 differing pixels.
- **To improve:**
  - edge labels ("yes", "no") have no background under them, so they sit on their lines;
  - a wide diagram scaled down to the column makes its text small (no zoom or sideways scroll yet);
  - code fences in the Markdown *editor* colour only some languages (TypeScript, not Rust): not asked for, noted.

### D-385 · Markdown spaced by what's on either side; the kitchen sink's Markdown story with coloured code and diagrams
- **Why (Chris):** "add examples of mermaid and specific language code blocks to the markdown example in the kitchen sink. Also please modify the markdown to have more natural padding between the elements. Right now everything is very tightly fit together."
- **Spacing:** the doc renderer put 7 px between every block. Now `block_gap` spaces them by kind:
  - in documents and chat (`document`, `embedded`):
    - 14 px between paragraphs, code blocks, tables and diagrams;
    - 24 px above an H1 or H2, 18 above smaller headings, 8 below any heading;
    - 4 px between list items;
  - hover popups stay tighter: 7, 10/9, 4 and 3.
  - Code blocks' padding is 10 px (was 6) everywhere.
- **The kitchen sink's Markdown story:**
  - two renderings of the same text: a document (as the Markdown preview draws it) and a chat message;
  - the text: headings, a list, a table, Rust, TypeScript and JSON blocks coloured by their grammars, a long Rust block that folds, a Mermaid flowchart and sequence diagram, and a broken diagram's message;
  - the story is built again on a theme switch, since diagrams carry the theme's colours.
- **How the kitchen sink gets colours:**
  - `oxide-ui` takes the workbench and four languages (Rust, TypeScript, JSON, Mermaid) as **dev-dependencies**, for the example only; examples aren't platform code, and the library names no language;
  - `oxide_workbench::language::code_styler(grammars)` (new) gives a host without a workbench the previews' code colours.
- **Snapshots scroll:** `OXIDE_SNAPSHOT_INPUT` takes `scroll:x,y,dy`, a trackpad's precise scroll, to check long views (in CLAUDE.md).
- **Verified:**
  - snapshots of the story in dark and light: its top, and scrolled to the diagrams;
  - doc renderer tests;
  - kit-spike (46 steps) and ui-spike (19 steps) `--verify-partial`: 0 differing pixels;
  - fmt, clippy, all tests.

### D-386 · An editable, windowed table: milestone 1, the `TableView` widget
- **Why (Chris):** "We need to create an editable windowed table view - for editing CSV, TSV, etc. But also will be useful for if/when we implement a database module." Chris chose (user):
  - CSV/TSV open as text with a Table view, as IntelliJ's Edit as Table and OxIDE's Markdown split;
  - every feature group: editing cells, rows and columns, selection with copy and paste, sort, filter and resize;
  - CSV and TSV, auto-detected.
- **Milestones**, each committed:
  1. the reusable widget (this entry);
  2. CSV/TSV: a language crate (separator, quoting and header detected, written back in the same style), the tab's Text / Text and Table / Table menu, table edits applied to the text as one undo step.
- **`oxide_ui::kit::widgets::TableView`**, over a `TableModel` trait:
  - the trait has rows, columns, headers, cells, editable, set cell or header, insert and remove rows and columns, and a version;
  - `MemoryTable` is a model in memory; a database's results can sit behind the same trait later.
- **Windowed:**
  - only rows and columns in view are shaped (cached by model cell, pruned past 4,000) and drawn;
  - scrolling moves pixels (`scroll_rect`): rows with their row numbers, columns with the header, the corner fixed, the scrollbars drawn again over what moved;
  - offsets in whole device pixels.
- **Selection and editing:**
  - a click selects a cell; ⇧-click, ⇧-arrows or a drag extend it to a range; the row numbers select whole rows;
  - Enter or a double-click edits; typing replaces the cell; Enter commits and goes down; Tab and ⇧Tab commit and go across; Escape cancels; ⌫ clears the selection;
  - editing uses the platform's `TextInput` in the cell (IME included);
  - ⌘C and ⌘X copy as tab-separated rows (as spreadsheets do), ⌘V pastes them from the active cell, adding rows past the end; one value pasted fills a selected range.
- **Sort and filter are views:**
  - clicking a header cycles ascending, descending, off (numbers by value, else text without case) with an arrow;
  - `set_filter` keeps rows containing the text in any cell;
  - the model's order isn't touched, and the active cell follows its row;
  - row numbers are the model's rows, so a sorted or filtered row still says where it is in the file.
- **Columns:**
  - starting widths are measured from the header and the first 200 rows (40–320 px);
  - dragging a header's right edge resizes a column.
- **Rows and columns:** `insert_row` (above or below), `delete_rows`, `insert_column` (left or right), `delete_column` and `rename_column`. A right-click tells the owner where (`on_menu`: a cell, a header, or below the rows), and the owner shows the menu.
- **Kitchen sink:** a Table story with 10,000 rows, a filter field and the right-click menu.
- **Verified:**
  - unit tests: sort and filter as views; editing from the keyboard; ranges copied, pasted and cleared; rows and columns inserted and deleted; scrolling both ways;
  - kit-spike `--verify-partial`, 14 new steps: added; scrolled 1 px down and across, 37 and 53 px, diagonally and back; a cell selected, moved, extended, typed into, committed; sorted. All 60 steps 0 differing pixels.
  - The steps scroll as a mouse wheel does, since steps that quick would be one trackpad gesture held to one axis (D-364).
  - Snapshots of the story: a range selected; sorted by age, a cell being edited.
- **Not yet:** undo inside the table on its own (in a file, the text's undo covers it, milestone 2), a resize cursor over header edges, multi-column sort, a header's own rename UI (the API exists).

### D-387 · CSV and TSV files open as text and an editable table (milestone 2)

Chris asked for an editable, windowed table for CSV, TSV and the like, and chose: such files open as text with a Table view (as IntelliJ's Markdown editor and preview), every feature group (cells; rows and columns; selection, copy and paste; sort, filter, resize), CSV and TSV detected automatically.

- **The language API:** `LanguageContributions::tables`, a `TableContribution` per language: the extensions it reads, `read(text, ext) -> TableText` (an optional header and the rows) and `write(table, original, ext) -> String`, which writes in the original's style. The platform names no format.
- **`oxide-lang-csv`:** `.csv`, `.tsv`, `.tab`.
  - **Reading:** RFC 4180 (quoted fields hold delimiters, doubled quotes and line breaks).
  - **The dialect:** `.tsv`/`.tab` are tab-separated. A `.csv` file's delimiter is whichever of `,` `;` tab `|` splits the first ten lines into the same number of fields, the most fields winning (`,` otherwise). Its line ending and final newline are kept.
  - **A header** is guessed: the first row has no numbers, and either a column is numeric below it or its cells are distinct and non-empty; the file needs more than one row.
  - **Writing** quotes only what needs it. An unchanged table writes back the same bytes (tests).
  - IntelliJ's expui CSV file icon (Apache-2.0, licence kept).
- **The workbench:** the preview split (D-316) gets a second kind of pane, `PreviewContent::Table`:
  - a filter field over a `TableView`, whose model is `table_file::FileTable` (the `TableText`, padded square for ragged rows; columns are "Column N" without a header);
  - the view menu reads Text / Text and Table / Table.
- **Keeping the two in step (`sync_table`, every frame, also while hidden):**
  - the table changed (its version): written with `write`, and the change from the old text to the new goes in as **one** minimal edit (`table_file::diff`, the common prefix and suffix trimmed). Undo takes a table edit back whole, and the language server and Local History see an ordinary edit;
  - the text changed (typing, undo, a reload): read again into the table;
  - the header chosen from the menu (Use First Row as Header / First Row Isn't a Header) is kept through reads.
- **Undo and Redo** with the table focused are the text's (one history, as IntelliJ's).
- **The right-click menu:** Copy, Paste; Insert Row Above or Below, Delete Rows; Insert Column Left or Right ("New Column"), Rename Column…, Delete Column; the header toggle. A right-clicked header becomes the active column (`TableView::select_column`). All groups' tables queue their right-clicks in one place (`EditorArea::table_menus`).
- **Verified:**
  - tests: the CSV crate's (RFC 4180 fields, dialects, headers, round trips); `FileTable`'s (ragged rows, the header moved, columns with the header, the minimal diff); and an editor-area test in which a table edit becomes the text, undo reaches the table, typing reads it again, and a row inserted through the view is written;
  - snapshots of a temp project: the CSV beside its table; a cell typed into, then a second edit undone with the table focused (the file kept the first); a filter; the header menu; a column inserted and the header toggled, each written to the file as expected;
  - kit-spike `--verify-partial`: 0 differing pixels.
- **Not yet:** reading is whole-file on each text change, fine for the thousands of rows typical of hand-edited files but not for 100 MB exports (a windowed model, reading on the syntax thread, would be the next step); `#` comment lines read as rows; quoted multi-line fields aren't sniffed for the delimiter (quotes are respected, line breaks inside them aren't). The database module would supply its own `TableModel`.

### D-388 · Shell scripts and WIT as languages

Chris asked for Bash, and highlighting for `.wit` files.

- **`oxide-lang-bash`, "Shell Script":**
  - **Files:** `.sh`, `.bash`, `.zsh`, `.ksh`, `.command`, `.bats`, using tree-sitter-bash 0.25 (MIT). zsh uses the Bash grammar, which reads most of it. Code blocks named `bash`, `sh`, `shell`, `zsh` or `console` are coloured in Markdown too.
  - **Highlighting**, curated for the first-match rule in IntelliJ's Shell Script colours:
    - keywords, plus the builtins that change the shell (`set`, `source`, `exit`, `return`, `trap`, …), as keywords;
    - `$VARS`, `${…}` and assigned names purple, with the brackets of `${ }`, `$( )`, `<( )` and `$(( ))` in the keyword colour;
    - strings and heredocs green, function names yellow;
    - commands and operators left plain.
  - **Structure:** functions fold and are symbols; so do `if`, loops and `case` blocks. Comments are `#`.
  - **Language server:** bash-language-server (`start`, installed or through npx). It gives ShellCheck's diagnostics when `shellcheck` is installed.
- **`oxide-lang-wit`, "WIT":** the WebAssembly component model's interface language, which our plugin interface (`wit/`) is written in.
  - **The grammar:** the Bytecode Alliance's tree-sitter-wit 1.4.0 (Apache-2.0 WITH LLVM-exception), pinned by git revision because it isn't on crates.io.
  - **Rejected:** crates.io's `tree-sitter-wit` 0.2.0 is a different, stale grammar. Its generated parser fails on worlds' `export name: func(…)`, and it has no `async`, `future`, `stream` or feature gates.
  - **Highlighting**, curated from upstream's Neovim query (which uses last-match):
    - declared names (interfaces, worlds, records, variants, enums, flags, resources, types) in the type colour;
    - functions yellow; fields purple; cases as constants;
    - builtin types; package paths; versions as numbers;
    - `@since`/`@unstable`/`@deprecated` gates as attributes;
    - `///` and `/** */` as doc comments.
  - **Structure:** items fold and are symbols. Comments are `//` and `/* */`. No language server.
- **Verified:**
  - tests: grammars and queries load; each language's captures on a sample; shell functions as symbols, both ways of writing them; `wit/oxide-plugin.wit` parses with no errors, its symbols `types`, `host`, `plugin`;
  - snapshots of a temp project with a build script and the plugin interface.
- **Not yet:**
  - files are matched by extension only, so `.bashrc`, `.zshrc` and extensionless scripts with a `#!` line aren't recognised. That needs file names and a first-line match on `GrammarContribution`, a platform change;
  - WIT has no file icon.
- **Licence files:**
  - `LICENSE-intellij.txt` beside IntelliJ's icons holds JetBrains' "Open-Source Build Terms", not the Apache License 2.0 that the icons' sources and our READMEs name. The copy in `oxide-lang-csv/icons` (D-387) now has the Apache text.
  - The copies in `oxide-lang-swift`, `oxide-lang-typescript` and `oxide-profile-swift` are left for Chris to decide.

### D-389 · IntelliJ's icons carry the Apache License (user)

D-388 found that the `LICENSE-intellij.txt` files next to icons ported from IntelliJ IDEA Community contained JetBrains' "Open-Source Build Terms". Those terms cover JetBrains' binary builds. The icons are under the Apache License 2.0: each SVG's header says so, and our READMEs name it. Chris agreed to correct every copy.

- **Changed:** `oxide-lang-swift`, `oxide-lang-typescript` and `oxide-profile-swift` now hold the Apache License 2.0 text, as `oxide-lang-csv`'s has since D-388. IntelliJ's `NOTICE-intellij.txt` stays beside each.
- **Added:** `oxide-lang-typescript/icons/README.md`, which was missing. It says where the icons came from and how they were modified (renamed only), as the porting rule asks. They are the same files as Swift's.
- **When porting from IntelliJ again:** take the licence text from the Apache License itself (or from the intellij-community source tree's Apache text), not from the repository's root `LICENSE.txt`.

### D-390 · Text fields take the inactive selected tab's colour (user)

Chris asked for text inputs on the background of a tab that is active but not focused.

- **The token:** `field.background` is now a reference to `tabs.selected` in both themes: `#26282c` dark (was `#45494a`) and `#e9eaee` light (was white). A theme that changes the tab colour changes the fields with it.
- **`SearchField`** (non-bare) now draws on `field.background`; it drew on the popup colour before. `TextField` already used the token.
- **The kitchen sink:** the Text field story's first two fields had no width and shrank to nothing in their wrapping row. They're now 220 px wide.

### D-391 · A list item's whole text hangs beside its bullet

Chris asked for list items' indent to apply to the whole item: a wrapped item's later lines started under its bullet.

- **The bullet is apart from the text:** `parse` takes the bullet ("•", "12.") off a list item's text into `Block::Text::marker`. Spans and links shift with the text.
- **Layout:** the bullet is shaped on its own and drawn at the item's indent, and the text, every row of it, at the indent plus the bullet's room. That room is the bullet's width plus 6 px, at least 16 px.
- **Indents:** levels are 16 px apart (was 14), so a nested bullet sits under its parent's text. A later paragraph in an item lines up with the item's text.
- **Numbers** are measured as if every digit were 0 and right-aligned, as browsers do, so "1." and "2." items' text lines up.
- **Rows of text** (`render_rows`) put the bullet back in front, and their existing hang applies. `plain_text` (accessibility, tests) includes it.
- **Copy:** copying a selection copies the text without bullets.
- **Verified:**
  - the renderer's tests, including the list markers split from their texts;
  - the kitchen sink's Markdown story, now with long, nested and numbered items: wrapped lines start under their text at each level, and numbered items line up;
  - kit-spike `--verify-partial`: 0 differing pixels.

### D-392 · New Session is a `SplitButton`, with no hover fill (user)

Chris asked for a proper component for Agent Sessions' New Session button, in the kitchen sink, without the hover background change.

- **The widget:** `oxide_ui::kit::widgets::SplitButton`.
  - **Look:** the action (an optional icon and a title) and a ▾, divided by a 1 px line, in one 5 px rounded `POPUP_BORDER` outline, 28 px tall.
  - **No fill on hover or press.** It's an outlined control on its panel, and a fill read as a selected row.
  - **Clicks:** `on_click` says which part was hit (`SplitPart::Action` or `Menu`); its owner shows the menu.
  - **Accessibility:** a group of two buttons, the ▾ with a menu popup.
- **Replaced:** the panel built New Session from a bordered `Panel`, two `FlatButton`s and a divider panel. That's now one widget, and the default agent's icon is set with `set_icon`.
- **The kitchen sink** has a Split button story: with an icon and without, each click logged with the part it hit.
- **Verified:**
  - a unit test: clicks on each part are told apart, and hovering repaints nothing;
  - snapshots of the story and of Agent Sessions with the pointer over the button.
- **Unchanged:** the panel's other flat buttons (Settings) still tint on hover.

### D-393 · iPhone previews show the device's rounded screen (user)

Chris asked for the iPhone preview to have the screen's curved corners, as each device has them.

- **Where the radius comes from:** the simulator device type's own capabilities. `SimDeviceType.capabilities["capabilities"]["DeviceCornerRadius"]` comes from the type's `capabilities.plist`: 62 pt for an iPhone 17 Pro, 0 for an iPhone SE. Apple's data covers every device, including future ones, so there's no table to keep. The dictionary is nested one level in Xcode 27, which a read-only probe of `SimDeviceType` found; the bridge reads both levels.
- **The bridge** (`bridge.swift`) sends `{"event":"screen","corner":62}` on each load. The profile turns it into `PreviewEvent::Screen { corner_radius }`, a new live-preview event.
- **The pane:**
  - **Frames:** `SurfaceView::set_corner_radius` (points). A frame is drawn with that radius scaled with it, and the hairline round it follows. Without a radius (My Mac) it keeps its 3 px rounding.
  - **Native layers** (a live window, D-347): `NativeLayer::corner_radius` rounds the `CALayerHost` in its own points, with Core Animation's continuous corner curve (the iPhone's shape), masking to it.
  - **Choosing another device** resets the radius until the new one reports.
- **Verified:**
  - a unit test: the layer's radius in its own points, a half-size frame's halved, 3 px without one;
  - a snapshot of a temp copy of `fixtures/swift-package` on the iPhone 18 Pro simulator, with the frame rounded as the device is. Before the nesting fix it was square;
  - the workspace tests, clippy, and kit-spike's and ui-spike's `--verify-partial`.
- **Not verified:** the native-layer path in a live window. Headless snapshots use frames, and I didn't open a live window on your screen to drive the device menu.
- **Snapshot note:** the preview window's pop-ups (device, appearance) don't draw in headless snapshots, though they work: Down and Enter chose the device here.

### D-394 · Moving tool windows: milestone 2, Right Bottom and Bottom Right (user)

Chris asked to implement dragging tool windows to rearrange them; this is D-383's second milestone.

- **Six places, as IntelliJ's:** `Anchor` gains `RightSplit` (Right Bottom: the right column's lower half) and `BottomRight` (the bottom row's right half). Move To lists all six by IntelliJ's names: Left Top, Left Bottom, Bottom Left, Bottom Right, Right Top, Right Bottom.
- **Pairs:** the left-column logic (D-220 to D-222) is now general (`PAIRS`).
  - The left column, the right column and the bottom row each hold two areas: either alone fills the place, both split it.
  - The place slides in when the first opens and out when the last closes, and a second slides in beside the first.
  - Each pair keeps its second area's share (`pair_fraction`, half to start): the columns divide their height, the bottom row its width. A share dragged to stays when the window resizes.
  - Hide All Tool Windows slides each place out as it is.
- **Stripes:** both stripes now have the same groups: the top, a second after a divider (hidden while empty), and after a space the foot (the bottom windows': Bottom on the left, Bottom Right on the right).
  - Dragging a stripe button works on either stripe by the same rule: before the divider is the first group; from it to the middle of the free space, the second; below that, the foot.
  - The right stripe hides when it holds no visible buttons.
- **Saved:** the workspace state's per-area arrays have six entries; files from before have four, and the new areas read as none. The `anchors` keys are `right_split` and `bottom_right`.
- **Verified:**
  - a test: Terminal dragged to the right stripe's foot goes to Bottom Right and fills the bottom row alone; Project at Right Top and Structure at Right Bottom share the right column half each; the anchors, share and shown window are saved;
  - the existing D-220/D-383 tests, the workbench tests under `OXIDE_VERIFY_LAYOUT=panic`, clippy;
  - snapshots of a temp project with buttons dragged (snapshot input `press`/`move`/`release`): Terminal at Bottom Right beside Problems at Bottom Left, half each; Agent Sessions over Project in the right column; the layout reopened from the saved state.
- **Seen, not caused by this:**
  - a Terminal shown when a project reopens has no session until it's used, in its default place too;
  - the test bench registers Problems twice.
- **Next (milestone 3):** dragging a window by its header.

### D-395 · Moving tool windows: milestone 3, dragging by the header (user)

D-383's last milestone: a tool window moves when you drag its header, as in IntelliJ.

- **A handle:** `Panel::on_drag` (oxide-ui) makes a panel draggable.
  - A press on it, or on anything in it that doesn't take the mouse (the title), is held.
  - Past 4 px, each move is a `PanelDrag::Move`, then a `Drop`. A press that doesn't move does nothing.
  - Every tool window's header has one, sending `StripeDrag::Header` to the same queue as stripe buttons.
- **Where it lands:**
  - On a stripe, as a button would (D-383, D-394).
  - Over the window, the nearest place (`region_slot`):
    - the outer quarter of either side: its top half is the side's first area, its bottom half the second;
    - the bottom quarter: its left half is Bottom Left, its right half Bottom Right;
    - the middle (the editors') isn't a place, so dropping there changes nothing.
  - It goes at the end of that place's group. In its own place it keeps its place, so a short drag doesn't reorder its button.
- **While dragging:**
  - the window's icon follows the pointer;
  - the place it would dock to is tinted and outlined;
  - its button's gap opens in the stripe group it would join (D-383).
- **Dropping** moves it there, shown if it was. The move is saved as Move To's is.
- **Verified:**
  - a test: a press without a move is no drag; dragged over the editors, the preview shows and nothing moves; dragged to the right quarter's lower half, Project goes to Right Bottom, still shown, and is saved;
  - snapshots of a temp project: mid-drag, Project's header held over the right lower quarter with that area tinted; after the drop, Project in the right column;
  - the workspace tests, the workbench tests under `OXIDE_VERIFY_LAYOUT=panic`, clippy, and kit-spike's and ui-spike's `--verify-partial`.
- **Not like IntelliJ:** IntelliJ can also float a window (drop it outside, or choose Float or Window). That isn't part of this.

### D-396 · Files known by name and by `#!` (user)

Chris asked for `.bashrc` and `.zshrc` to be supported (D-388 left them out: everything went by extension).

- **The contribution:** `LanguageContributions::file_types`, a `FileTypeContribution` per type. It gives an extension to treat the files as, and how to recognise them:
  - **by exact name** (IntelliJ's file name patterns);
  - **by the interpreter on a `#!` line**, for a file with no extension (IntelliJ's hashbang detection). `#!/bin/bash`, `#!/usr/bin/env -S zsh -f` and versioned names (`sh5.2`) are read.
- **One lookup:** `language::file_ext(path)` is the file's own extension, else its file type's by name, else what its first line said (`note_first_line`, called when the workbench opens a file and when the syntax classifier reads one).
  - Every lookup that went by extension now goes through it: highlighting, comment tokens, the language server and its `languageId`, runnables, debuggability, live previews, tables, Find Usages' colouring and the Find in Files previews.
  - Icons go through `icon_for_name` (by name, for the Project tree) and `icon_for_path` (tabs, breadcrumbs: also by `#!`).
  - The registry is global (the lookups are in many places without the workbench), and registering only adds, since languages are always active. That also keeps parallel tests from undoing each other's.
- **Shell Script's:**
  - Bash: `.bashrc`, `.bash_profile`, `.bash_login`, `.bash_logout`, `.bash_aliases`, `.profile`, `bashrc`, `bash_profile`, `profile`, `.envrc`, `.xprofile`, `PKGBUILD`, `APKBUILD`; interpreters `bash`, `sh`, `dash`, `ash`, `ksh`, `mksh`.
  - zsh: `.zshrc`, `.zshenv`, `.zprofile`, `.zlogin`, `.zlogout`, `zshrc`, `zshenv`, `zprofile`; interpreter `zsh`.
- **Verified:**
  - a test of the names, the hashbang parsing, unknown interpreters, extensions kept, and typed icon names;
  - snapshots of a temp folder: `.bashrc`, `.zshrc` and `PKGBUILD` with the shell icon in the Project tree and highlighted; an extensionless `deploy` with `#!/usr/bin/env bash` highlighted, with the shell icon on its tab;
  - the workspace tests and clippy.
- **Limits:**
  - the Project tree shows an extensionless script's icon by name only (reading every file's first line for icons isn't worth it), so `deploy` has the text icon there until a later change;
  - a `#!` line typed into an open file takes effect when it's next opened;
  - plugins' manifests can't declare file types yet. They go into the manifest when a plugin needs them (ADR 0018's rule).

### D-397 · File-type coverage in PLAN.md; group 1, known languages by name (user)

Chris agreed the file-type hit list and asked to work through it. He added two richer editors: a settings screen for `.xcodeproj` as Xcode's, and live shader previews (fragment shaders on a 2D plane or a 3D model). The list and both editors are now PLAN.md §2.16, in five groups.

- **Group 1, done:**
  - **TOML:** `Cargo.lock`, `rust-toolchain`, `poetry.lock`, `uv.lock`, `pdm.lock`, `Pipfile`.
  - **JSON:** `Package.resolved`, `.babelrc`, `.eslintrc`, `.prettierrc`, `.stylelintrc`, `.jshintrc`, `.swcrc`, `.watchmanconfig`, `composer.lock`, `Pipfile.lock`, `flake.lock`, `deno.lock`; `.ipynb` by extension.
  - **JSON with comments:** `tsconfig*.json` (the usual names), `jsconfig.json`, `devcontainer.json`, `deno.json`, `biome.json`. Sent to the JSON server as `jsonc`, so comments aren't errors.
  - **YAML:** `.clang-format`, `_clang-format`, `.clang-tidy`, `.yamllint`.
- **A name now wins over an extension** in `file_ext` (D-396 had the extension first). `Cargo.lock`'s `.lock` and `tsconfig.json`'s `.json` are less specific than their names.
- **Verified:**
  - D-396's test extended: a lock file named as TOML is TOML, `yarn.lock` keeps `lock` (the platform test uses a neutral name, as the boundary test requires);
  - a snapshot of a temp folder: `Cargo.lock` with the TOML icon; `tsconfig.json` with `//` and `/* */` comments highlighted as comments and no error marks; `.clang-format` with the YAML icon;
  - the workspace tests and clippy.

### D-398 · File types, group 2: configuration files, Dockerfiles, Makefiles, patches

PLAN.md §2.16, group 2. Four language crates, each with curated queries (first-match order, OxIDE's capture names, upstream credited and licences kept), comments, IntelliJ's expui file-type icons (Apache-2.0, as before), and folds and symbols where the format has them.

- **`oxide-lang-config`:**
  - **INI** (tree-sitter-ini, Apache-2.0): `.ini`, `.cfg`, systemd units and desktop entries; by name `.npmrc`, `.pypirc`, `.pylintrc`, `.coveragerc`, `.flake8`, `.hgrc`. Sections are symbols (breadcrumbs, Structure) and fold. Comments `;`.
  - **Git config** (`.gitconfig`, `.gitmodules`, `.git-credentials`): the same grammar with `#` comments.
  - **Properties** (tree-sitter-properties, MIT): `.properties`, and `.env` files (`.env`, `.env.*`, `*.env`).
  - **EditorConfig** (tree-sitter-editorconfig, MIT): section globs in the type colour, as TOML's tables.
  - **Ignore files** (tree-sitter-gitignore, MIT): `.gitignore`, `.dockerignore`, `.npmignore`, `.prettierignore`, `.eslintignore` and eight more. Patterns plain, negation and wildcards as keywords.
- **`oxide-lang-docker`** (tree-sitter-containerfile, MIT, which reads Dockerfiles too):
  - **Files:** `Dockerfile`, `Containerfile`, `Dockerfile.*`, `.dockerfile`.
  - **Injections:** `RUN` bodies and heredocs as Bash; `COPY` heredocs by their file's type.
  - **Structure:** `FROM` stages as symbols.
  - **Server:** `docker-langserver --stdio` (`dockerfile-language-server-nodejs`, else through npx).
- **`oxide-lang-make`** (tree-sitter-make, MIT):
  - **Files:** `Makefile`, `makefile`, `GNUmakefile`, `Makefile.*`, `.mk`, and scripts whose `#!` runs make.
  - **Highlighting:** targets as functions (IntelliJ's), special targets as keywords, variables and automatic variables as constants, recipes as Bash (our own injection on `shell_text`).
  - **Structure:** rules fold and are symbols.
- **`oxide-lang-diff`** (tree-sitter-diff, MIT): `.diff`, `.patch`, and Markdown code blocks marked `diff`. Additions and deletions use two new theme keys, `diff.plus` and `diff.minus` (the string and error colours, both themes); hunk headers are labels. Each file's changes fold and are symbols.
- **Platform:** file-type names take one `*` (`name_matches`), for `Dockerfile.*`, `.env.*`, `tsconfig.*.json`.
- **Left from group 2:**
  - `.gitattributes` and `justfile`: their grammar crates (tree-sitter-gitattributes 0.1.6, tree-sitter-just 0.2.0, and just's repository now) depend on tree-sitter 0.20 or 0.25 itself. `tree-sitter` declares `links`, so a second version can't join our 0.27. The way through is vendoring their generated parsers into our language crates (a C build like the grammar crates', D-072), which needs its own decision.
  - `.conf` stays plain text: those files have no one format (nginx's isn't INI).
- **Verified:**
  - tests: every grammar and query loads; files by name (`.dockerignore`, `.env.local`, `.gitmodules`, `setup.cfg`); the name patterns;
  - snapshots of a temp folder: a two-stage Dockerfile (instructions, the `RUN` line as Bash, its server starting); a Makefile (targets, `.PHONY`, variables, `$(wildcard)`, recipes as Bash); a patch (red and green lines, the hunk header); `.gitconfig` with its sections in the breadcrumbs; `.gitignore`, `.env.local` and `.editorconfig`; every icon in the Project tree;
  - clippy and the workspace's libraries, binaries and tests.
- **Not verified:** the examples. Someone is moving `oxide-ui`'s kitchen sink into a `kitchen_sink/` folder as I write (files minutes old, `components.rs` not there yet), so `cargo fmt --all` and the examples don't build. I left those files alone and checked everything else.

### D-399 · The kitchen sink becomes a style guide

- **What (Chris):** "act not just as a mini app to show off the UI but … a style guide as well. It should look excellent, and not like a throwaway. Each component should come with a small blurb about its purpose, and provide a playground, where we can play with the options."
- **Decided:**
  - **Still an example of `oxide-ui`**, now a folder (`examples/kitchen_sink/`: `main.rs`, `chrome.rs`, `foundations.rs`, `components.rs`); same command and run configuration.
  - **Laid out as OxIDE:** two islands on the shell; a sidebar with the brand, a filter field and the pages by group (Start, Foundations, Actions, Inputs, Navigation, Collections, Layout, Content, Feedback, Overlays); a bar with the page's path and the theme switch; a console of events at the foot.
  - **Every component page:** a group label, the title, a lead saying what it's for, chips for its type and the decisions behind it; a **playground** (a dotted stage, its options beside it, and the Rust that makes the preview below, coloured as code); its **variants** (the old stories, now in cards); **guidelines**, do's and don'ts.
  - **Options are data** (`Knob::Toggle`, `Choice`, `Text`); a page gives `play` (the preview from the values) and `code` (its code). A change rebuilds only the stage and the code (the stage's rect is invalidated, layout moves repaint themselves); Reset restores defaults; a theme switch keeps the values.
  - **Foundations pages:** Overview (principles, every page by group), Colour (44 tokens by role: name, key, current value, use), Typography (scale, code, the text colours), Iconography (by group), Spacing and shape (4 px steps, radii, `theme::metrics()`).
  - **The guide's own widgets stay in the example** (`Prose`, a paragraph that wraps with `code` spans; `NavItem`; `Stage`): nothing in the library changed. If wrapped prose is wanted elsewhere, `Prose` is the start of a library widget.
- **Verified:** every page (26) snapshotted in Dark and Light with `OXIDE_VERIFY_LAYOUT=1` (no mismatches); scripted input changing a text option, a choice and a toggle (preview and code follow), filtering the sidebar, choosing a page from it and switching the theme; clippy for the workspace and the example; workspace tests.
- **Not verified:** a live window (only headless snapshots; no screen recording); the guidelines' wording is mine, from the decision log and IntelliJ's conventions: Chris may want to edit it.
- **Revisit:** when `kit::view` gets used for forms, the options column could be built with it; when a widget changes its options, its page's knobs and `code`.

### D-400 · Vendored parsers: `.gitattributes` and justfiles (user)

The end of PLAN.md §2.16's group 2. D-398 left these two out: their grammar crates (tree-sitter-gitattributes 0.1.6 on tree-sitter 0.20; tree-sitter-just 0.2.0, and its repository today, on 0.25) depend on tree-sitter itself. `tree-sitter` declares `links`, so another version can't join our 0.27. Chris said to keep going with them.

- **The rule (CLAUDE.md, approved C dependencies):** where a grammar's crate links another tree-sitter, its generated parser is vendored into the language crate's `grammar/` and built by its `build.rs` with `cc`, as the grammar crates build theirs. The C is the same; only where it lives changes.
  - The language crate exposes it through `tree-sitter-language`'s `LanguageFn`, as grammar crates do.
  - The parsers are unmodified, with their licence and a README saying where they came from.
  - It's still one tree-sitter in the build.
- **`.gitattributes`** (in `oxide-lang-config`; `grammar/gitattributes`, MIT, about 116 KB):
  - patterns plain and wildcards as keywords, as ignore files;
  - git's own attributes (text, eol, diff, merge, filter…) as keywords, others as properties;
  - `-`/`!` markers as operators, values as strings, macros (`[attr]`) as keywords;
  - mistakes (a negated pattern, a trailing slash) as errors;
  - `#` comments.
- **justfiles** (`oxide-lang-just`, `grammar/` with its scanner, about 312 KB):
  - **Highlighting:** recipes and dependencies as functions, variables and aliases as constants, settings as keywords, attributes as attributes, `{{ }}` and backticks as special punctuation.
  - **Injections:** recipe bodies and backtick commands as Bash. A recipe with its own `#!` line is left as text, and `set shell` to another shell isn't followed.
  - **Structure:** recipes fold and are symbols.
  - **Files:** `justfile`, `Justfile`, `.justfile`, `.just`.
  - **Icon:** IntelliJ's shell icon, since it has none for `just`.
  - **Licence:** the repository's LICENSE is Apache-2.0 (kept); its crate metadata says MIT.
- **Verified:**
  - tests: both grammars and queries load; git's own `.gitattributes` forms parse without errors; a justfile parses without errors with two recipes as symbols;
  - snapshots of both files;
  - `cargo fmt --all`, clippy and the workspace tests, the examples included again now the kitchen sink's move (D-399) is in.

### D-401 · File types, group 3 (first batch): HTML, C and C++, Protocol Buffers, GraphQL, SQL, Python

PLAN.md §2.16 group 3, its first batch: six language crates, each with curated queries (upstream credited, licences kept), comments, folds, symbols where the language has them, and IntelliJ's expui icons.

- **HTML** (tree-sitter-html):
  - `.html`, `.htm`, `.xhtml`, `.shtml`;
  - tags in the tag colour, attribute names plain, values as strings, entities as escapes (IntelliJ's);
  - `<script>` as JavaScript and `<style>` as CSS (injections); Markdown code blocks marked `html` are coloured too;
  - `vscode-html-language-server` (as JSON's and CSS's, from `vscode-langservers-extracted`, else npx).
- **C and C++** (tree-sitter-c, tree-sitter-cpp):
  - **Queries:** upstream's C query starts with a generic `(identifier) @variable`, which under the first-match rule would beat every later pattern on identifiers, so functions would never colour. I wrote C's in first-match order. C++'s is its own patterns, then C's, as upstream's extends C's.
  - **Colours (CLion's):** macros in the macro colour, `ALL_CAPS` constants and fields purple.
  - **Files:** `.c` is C; `.h` and the C++ extensions are C++, as CLion reads headers.
  - **Structure:** functions, structs, unions, enums, classes and namespaces fold and are symbols (a function by its signature line).
  - **clangd:** from PATH, else where the Command Line Tools, Xcode or Homebrew's LLVM put it (checked on disk; nothing run). One server for both, C as `languageId` `c`.
- **Protocol Buffers** (tree-sitter-proto): upstream's query is already specific-first; `@spell` dropped. Messages, enums, services and rpcs fold and are symbols. No server yet (buf's and protols need installing).
- **GraphQL** (tree-sitter-graphql): the crate ships no queries, so this one is OxIDE's own, after nvim-treesitter's for the same node names:
  - type names in the type colour, fields purple, arguments and variables as parameters;
  - directives as annotations, descriptions as doc comments;
  - definitions fold and are symbols.
  No server yet (it needs a project's schema config).
- **SQL** (tree-sitter-sequel, a broad grammar for the common dialects): `.sql` and dialect extensions. Upstream's query is adapted: numbers before the generic literal (first-match), and Neovim's names mapped (`@attribute` on `ASC`/`DESC`, `@storageclass` and `@conditional` to keywords; `@field` to property). Statements fold. No server yet; the database module would bring a schema.
- **Python** (tree-sitter-python):
  - **Query:** curated in first-match order (upstream also starts with a generic identifier).
  - **Colours (PyCharm's):** decorators as annotations, `self` and `cls` as keywords, docstrings (a module's, class's or function's first string) as doc comments, builtins called, classes called (`User(…)`) as types, `ALL_CAPS` constants.
  - **Structure:** classes and functions fold and are symbols.
  - **Files:** scripts by their `#!` (`python`, `python3`, `pypy`, `uv`); `requirements*.txt` by name (IntelliJ's icon, `#` comments).
  - **Server:** pyright (`pyright-langserver --stdio`, else through npx with `--package=pyright`).
- **Checked along the way:** in a Python snapshot `self` looked plain to me. I measured the pixels: it's `#cc7832`, the keyword colour. I had been sampling the wrong columns (the line is indented); the query and the editor agree.
- **Verified:**
  - tests: every grammar and query loads; Python's captures (class, function, `self`, a type); its classes and functions as symbols;
  - snapshots of a temp folder: HTML with its CSS and JavaScript coloured; C (macros, a struct, functions, fields, strings); Python (docstrings, a decorator, f-strings, builtins); GraphQL; a proto file; a SQL query and a `CREATE TABLE`; every icon in the Project tree;
  - `cargo fmt --all`, clippy, and the workspace tests.
- **Next in group 3:** LESS, Svelte, Vue and Astro (Vue's and Astro's parsers vendored, D-400), then the shaders (WGSL, GLSL, Metal on the C++ grammar).

### D-403 · A radio group; the style guide's sidebar hairline, fainter dots, dialogs that close

- **What (Chris):** a hairline under the kitchen sink's sidebar when scrolled; fainter dots in the playground; "create and use a radio control for markdown Content in playground" (its four titles were cut off in a segmented control); and a way out of the dialog that Popups and menus shows.
- **`kit::widgets::RadioGroup`** (new, reusable): one of a few options, each a 14 px round mark (`CHECKBOX` and its border at rest; `CHECKED` with a 6 px `TEXT_ON_ACCENT` dot when chosen) and a title; stacked, or `horizontal()`. Decided: **the group is one focus stop**, as macOS and IntelliJ's button groups, rather than a focus stop per option. The arrows move the choice (Up and Left back, Down and Right on, stopping at the ends) through `perform`/`validate`, and the chosen mark shows the D-276 focus border. A change repaints only the two marks involved. To accessibility it's a `RadioGroup` with its label and the chosen option as its value (no per-option virtual children yet).
- **Kitchen sink:** a `Knob::Radio` option (Markdown's Content now uses it, with fuller titles), and a Radio group page under Inputs. The sidebar has a 1 px row under its filter that takes `SEPARATOR` while the list's offset is past 0 (one read per frame in `will_draw`, repainting only that row when it changes; always its row, so nothing moves). The stage's dots are `LINE` at 45% alpha. The dialog's choice is now read in `will_draw`, which closes it (`close_overlay`) and logs the button. The Don't mark is "×": Inter has no "✕" and it drew as a bar.
- **Verified:** two unit tests (the arrows move the choice and stop at the ends; stacked and side-by-side sizes); snapshots of the Markdown and Radio group pages, the sidebar scrolled (the hairline shows), the dialog open, then closed by Cancel and by Escape (`cancelOperation`) with the console saying so; clippy and the workspace's tests.
- **Not verified:** the radio group with VoiceOver; a live window.

### D-402 · File types, group 3 (second batch): LESS, Svelte, Vue, Astro

PLAN.md §2.16 group 3, its second batch.

- **LESS** (in `oxide-lang-css`, tree-sitter-less, MIT):
  - **Query:** LESS's own patterns (its `@variables` as constants, as SCSS's `$variables`; `@import`; functions), then CSS's query, as LESS's grammar extends CSS's and its upstream query only adds to CSS's.
  - **Server:** the CSS server, with LESS as `languageId` `less`.
  - `//` and `/* */` comments.
- **`oxide-lang-web`, web components:** each format is HTML plus its own blocks and expressions. Each query is its own patterns, then a shared markup query with HTML's colours. Upstream's Neovim queries `inherit` that part, which our engine doesn't do.
  - **Injections:** scripts and expressions are TypeScript (a superset of JavaScript), styles SCSS (a superset of CSS). They aren't read from `lang`: upstream does that with overlapping patterns, which would make two layers for one element.
  - Elements fold; `<!-- -->` comments.
  - **Svelte** (tree-sitter-svelte-ng, MIT): block tags (`{#if}`, `{:else}`, `{/if}`, `{#each}`…) as keywords with their marks; `{…}` expressions as TypeScript. Its server: `svelteserver --stdio` (`svelte-language-server`, else npx). IntelliJ has no Svelte icon, so it gets HTML's.
  - **Vue** (tree-sitter-grammars/tree-sitter-vue at `ce8011a`, MIT): **parser vendored** (D-400; its crates build against tree-sitter 0.20 or not at all). Directives (`v-if`, `:prop`, `@click.prevent`) as keywords, their arguments as properties. `{{ }}` and directive values are TypeScript; a directive's value has no string colour of its own, so TypeScript's show on plain text (found in a snapshot, fixed with `@none` as upstream does).
  - **Astro** (virchau13/tree-sitter-astro at `213f6e6`, MIT): **parser vendored** (D-400). The frontmatter, `{…}` expressions and scripts as TypeScript.
  - **Not yet:** Vue's and Astro's servers. Both need TypeScript's SDK path in their setup, a follow-up.
- **Verified:**
  - tests: every grammar and query loads; the vendored Vue and Astro parsers and Svelte's read real components without errors;
  - snapshots of a `.vue` (directives, `{{ }}`, a `<script setup lang="ts">` and a scoped style, each coloured as its language), a `.svelte` (block tags, expressions, TypeScript, CSS), an `.astro` (frontmatter, expressions, a component tag, a style) and a `.less` file (variables, a mixin with a parameter, functions);
  - the directive fix measured by pixel: `count++`, `ready` and `label` are `#a9b7c6`, plain text;
  - `cargo fmt --all`, clippy, the workspace tests, and one tree-sitter in the build.

### D-404 · A Material-style spinner

- **What (Chris):** "replace the dot spinner with a smoother more material-esque one".
- **Decided:** `draw_spinner` (the `Spinner` widget and a working tab's mark) draws Material's indeterminate circular progress instead of IntelliJ's eight stepping dots (D-355): an arc in `UI_TEXT_SECONDARY`, stroke 14 % of its size (at least 1.5 px), turning once every 2 s while each 1.33 s cycle grows it from 3 % to 78 % of the circle (the head eased in and out) and shrinks it back (the tail), ending 0.75 turns on so the next cycle carries on from there.
- **How, within two primitives:** the renderer has quads and glyphs only (no arcs), so the stroke is round quads every 0.3 px along the arc (about 70 at most for 12 px). Their union reads as one stroke with round caps. No new primitive.
- **Energy:** it repaints only its rect, 60 times a second, while it's shown (the dots stepped every 100 ms). It still costs nothing when hidden, and it only shows during work.
- **Verified:** a unit test samples the arc every millisecond over 6 s (across cycle boundaries): neither end moves more than 1 % of a turn between samples, and its length stays between 3 % and 78 %. Snapshots of the Progress page at three moments, enlarged. kit-spike and ui-spike `--verify-partial`: 0 differing pixels. Clippy and the workspace's tests.
- **Not verified:** how it looks in motion on a live window (snapshots are stills). `editor-spike --verify-partial` stops at its `*/` re-parse check (syntax, not drawing; another session has language changes in progress), so its steps after that weren't run.

### D-405 · File types, group 3 (last batch): shaders (WGSL, GLSL, Metal)

PLAN.md §2.16 group 3, its last batch: `oxide-lang-shaders`. The shader live preview stays its own milestone in §2.16.

- **WGSL** (tree-sitter-wgsl-bevy, MIT): WGSL plus Bevy's naga_oil `#import`/`#ifdef`, so a Bevy project's shaders read too. Its crate ships no queries, so this one is OxIDE's own, in RustRover's WGSL colours:
  - attributes (`@fragment`, `@group(0)`) as annotations;
  - built-in types (`vec4`, `f32`, `mat4x4`, `texture_2d`… the grammar's own tokens) and declared ones in the type colour; capitalised constructors as types, other calls as functions;
  - struct members purple, address spaces and access modes as keywords.

  The keyword list is the grammar's own tokens: it follows an older WGSL (`type` aliases, no `const`; the first draft named `alias` and `const`, and the query didn't compile).
- **GLSL** (tree-sitter-glsl, MIT, which extends C's grammar):
  - **Query:** its qualifiers (`in`, `out`, `uniform`, `layout`, precision…) and `gl_` built-ins, then C's query, which `oxide-lang-c` now exports (`C_HIGHLIGHTS`), as upstream's `inherits: c`.
  - **Files:** `.glsl` and the stage extensions (`.vert`, `.frag`, `.comp`, ray tracing's…).
- **Metal** (C++'s grammar: the Metal Shading Language is C++14):
  - **Query:** Metal's own patterns, then C++'s and C's (`CPP_HIGHLIGHTS`). Address spaces and function kinds (`device`, `constant`, `threadgroup`, `fragment`, `kernel`…) as keywords (the grammar reads them as names), and `[[attributes]]` as annotations, as Xcode colours them.
- **Shared:** functions and structs fold and are symbols; `//` and `/* */` comments.
- **Icon:** IntelliJ has no shader icon, so this is OxIDE's own: a triangle in a rounded square, in the file-type style.
- **No servers yet:** wgsl-analyzer and glsl_analyzer need installing; Metal's is Xcode's own.
- **Verified:**
  - a test per shader language on a fragment shader: WGSL's struct, function, `@fragment`, `vec2` and member; GLSL's `uniform`, `gl_FragCoord` and `main`; Metal's `fragment`, `device`, `[[stage_in]]` and function;
  - snapshots of a WGSL sky shader and a Metal fragment shader;
  - `cargo fmt --all`, clippy, the workspace tests.
- **Group 3 is done**, but for the servers listed as follow-ups in D-401 to D-403. Group 4 (breadth) is next.

### D-406 · A progress bar, flat or wavy

- **What (Chris):** "add a progress bar variant too, and I kind of like that Material sinusoid wavy progress bar".
- **`kit::widgets::ProgressBar`** (new, reusable): determinate (0 to 1) or indeterminate; flat (4 px) or wavy (Material 3's expressive indicator). The fill is `CHECKED`, the progress blue the status bar's tasks use; the track is `FILL_STRONG`, 4 px away from the fill; a stop dot marks the end while determinate. The wave is 3 px thick, 2.5 px high and 24 px long, travels at 30 px/s, and eases from flat over half a wavelength at each end of the fill. Indeterminate: two segments chase across every 1.8 s, heads and tails eased in and out (Material's motion, simplified). A new value eases in over 300 ms.
- **How:** like the spinner (D-404), the wave is round quads 0.4 px apart (no new primitive). A 400 px wave is about 1,000 quads.
- **Energy:** redraws of just the bar, 60 a second, only while it moves: indeterminate, wavy and between 0 and 1, or easing to a new value. A flat determinate bar at rest asks for nothing. (A wavy bar keeps moving while work is under way, as Material's does; at 0 or 1 it's still.)
- **Not done:** the workbench's own bars (the status bar's background tasks, the run window's test bar) still draw themselves; they could move to this widget.
- **Kitchen sink:** a Progress bar page under Feedback: options for style, mode, value and width, a +10% button to see the fill ease, and both styles' variants.
- **Verified:** three unit tests (the track leaves a gap around the fill; indeterminate segments stay in the bar, heads ahead of tails, and never jump between milliseconds; a new value eases in); snapshots of the page in Dark and Light, and the wave enlarged; clippy and the workspace's tests.
- **Not verified:** motion in a live window (snapshots are stills).

### D-407 · Text fields with more text than room: scrolling, or wrapping and growing

- **What (Chris):** "When a text goes beyond the bounds of the input, we need to allow either scrolling or a multiline auto-expanding switch." Before, `TextField` drew its text from the left edge and clipped it: past the edge the text, and the caret, just went out of sight.
- **One line (the default) scrolls sideways**, as `NSTextField`: after the caret moves or the text changes, the field scrolls just enough to show the caret, with room for it after the last glyph. It never scrolls further than the text needs, and doesn't scroll at all when the text fits. A trackpad's sideways scroll moves it while the text is wider than the field, and goes on to what holds the field otherwise. Unfocused, the field shows its start (AppKit's behaviour, and what a form reads best as). Scroll offsets are whole device pixels. The field repaints itself to scroll; it's a small widget, so there's no `scroll_rect`. The clip reaches 3 px into the padding, so a cut-off glyph shows there's more.
- **`.multiline()` / `.max_lines(n)` wraps and grows** (the "auto-expanding switch"). The text wraps to the field's width and the field grows a row at a time, from 28 px, up to `n` rows (6 by default), then scrolls up and down to keep the caret in view; a trackpad scrolls it too. Up and Down move to the same x on the row above or below (from the first row Up goes to the start, from the last Down to the end; ⇧ extends). The text stays one paragraph (a paste's line breaks still become spaces, Enter still goes to the form), so `TextInput` is unchanged; line breaks of its own can come when something needs them. Wrapped rows are clipped to the text's area so a scrolled row shows no sliver in the padding.
- **Platform additions:**
  - `EventCx::set_needs_measure()`: a widget whose own state changes its size asks to be measured again; only it and what it moves are laid out again (D-366's incremental layout). A field calls it after each edit when it wraps.
  - `ShapedLine::caret_at(byte)` (x and its row's top and bottom, right at the end of a wrapped block, where `x_for_byte` gives the widest row's end) and `row_count()`.
- **Kitchen sink:** the Text field page's options gain Overflow (Scroll, Wrap and grow) and Most lines; its default value is a path longer than the field; a variant shows both.
- **Verified:**
  - four unit tests: a long line scrolls to the caret (whole device px), back to 0 at the start and when unfocused; text that fits never scrolls; a wrapping field typed into word by word grows exactly twice (one, two, three rows) and then scrolls with the caret in view; Up and Down move between rows and Up from the first row reaches the start;
  - snapshots: unfocused (its start), typing into a wrapping field to its limit (no sliver), and the variants, with `OXIDE_VERIFY_LAYOUT=1` (no mismatches);
  - kit-spike and ui-spike `--verify-partial`: 0 differing pixels.
- **Not verified:** a trackpad scroll in a live window; IME composition across a wrap (its underline is drawn per row, untested). Workspace tests pass; clippy is clean for `oxide-ui` and `oxide-render` (its two warnings in `oxide-workbench/src/lib.rs` are another session's uncommitted work). editor-spike's damage steps match; it then stops at its `*/` re-parse check, as before this change (D-404).

### D-408 · The assorted language servers; fetching with the user's package manager (user)

Before group 4, Chris asked for the language servers groups 2 and 3 left out. He chose:
- **TypeScript-based servers:** the project's own TypeScript only (TypeScript 7 can't serve them; see below), with a notification asking for one when it's missing;
- **Other servers:** installed first, else fetched, with whatever package manager the user has configured: a new option beside the JavaScript engine.

- **Fetching with the user's package manager:**
  - **Platform:** `agents::installed_or_fetched` replaces `installed_or_npx`. A program that isn't installed is fetched through a `Fetcher`, which a language contributes (`LanguageContributions::fetcher`). Agents and language servers share it; the default is npx, as before.
  - **The setting:** Settings ▸ Languages & Frameworks ▸ JavaScript Runtime ▸ Engine ▸ **Package manager** (Automatic, npm, pnpm, Yarn, Bun; per project).
    - Automatic goes by the project's lockfile, else npm.
    - A manager that isn't installed gives way to one that is (npm, pnpm, Bun, Yarn).
    - The commands: `npx -y --package=`, `pnpm --package= dlx`, `yarn dlx -p` (Yarn 2+), `bunx --package`.
  - **Why the language, not the profile:** it lives in the TypeScript language (`packages.rs`), which is always active, so a Python project's pyright is fetched the same way. The JavaScript profile, where the engine setting lives, is only active in JavaScript projects.
  - **Boundary:** the crate only builds the command line, and the boundary test allows `"npm"` in that one file.
- **Starting a server per project, or saying why it can't** (platform):
  - `LanguageServer::init_for(root)` gives more `initializationOptions` for a root (merged over `init_options`), or why the server can't start there.
  - `install_hint` says how to install a server that can't be fetched.
  - Either message shows where "not found" would, and goes to the Notifications window: analysis collects them (`Analysis::notices`), and the workbench files each one (`notify_all`). The first version kept only the last of a batch, and a snapshot showed one notification where there were two.
- **The servers:**
  - **Vue:** `@vue/language-server` 2 in its standalone mode (`hybridMode: false`). Vue's 3 only works beside a TypeScript server running Vue's plugin, with the editor relaying requests between them; that's a bigger piece of work, for later. Pinned to 2 when fetched; an installed 3 would be used as found.
  - **Astro:** `astro-ls`.
  - **Both** take the project's TypeScript as `tsdk`: the nearest `node_modules/typescript` at or above the server's root (the nearest `package.json` folder).
    - None found: "needs the project's own TypeScript: add it to the project".
    - Only TypeScript 7: "can't load yet". TypeScript 7.0.2 (npm's `latest`) exports only a version file and an unstable API; Volar needs `lib/typescript.js`.
    - Either way the server isn't started, and nothing else is substituted.
  - **Protocol Buffers:** buf (`buf lsp serve`, from `@bufbuild/buf` when fetched), rooted at the nearest `buf.yaml` or `buf.work.yaml`.
  - **GraphQL:** `graphql-lsp server -m stream` (`graphql-language-service-cli`), rooted at the nearest GraphQL config, which tells it the schema.
  - **SQL:** `sql-language-server up --method stdio`: keyword completion and linting; a connection file gives it a schema.
  - **WGSL:** wgsl-analyzer, when installed (`~/.cargo/bin` searched). The hint: `cargo install --git https://github.com/wgsl-analyzer/wgsl-analyzer wgsl-analyzer`.
  - **GLSL:** glsl_analyzer, when installed (`~/.local/bin` searched). The hint: its GitHub releases.
  - **Metal:** no language server exists.
- **Verified:**
  - tests: each package manager's command line, with and without a separate binary; Automatic by lockfile, a choice winning, falling back to an installed manager, none at all; the project's TypeScript found, missing, and 7; Vue's `tsdk` init options; the boundary test with the new allowance;
  - a snapshot of a temp project with a `.vue` and a `.wgsl` file, no TypeScript and no wgsl-analyzer: neither server started, the status bar gave the reason and the install line, and the Notifications badge counted both;
  - `cargo fmt --all`, clippy, the workspace tests.
- **Not verified:**
  - buf's, GraphQL's, SQL's, Vue's and Astro's servers actually running. Each would be downloaded on first use, and Chris stopped me fetching servers to probe them, so they wait for his go-ahead or his own first use.
  - Yarn 1, which has no `dlx`; its users should choose npm.
  - The new setting in the Settings window, which headless snapshots don't show.

### D-409 · Pop-up buttons' options highlight under the mouse

- **What (Chris):** "For the pop-up button let's have some hover state on the items."
- **Decided:** the highlight follows the mouse, rather than a separate hover fill beside the keyboard's selection. One highlight for mouse and keys is how macOS menus and IntelliJ's combo boxes behave: move the mouse to a row and it's the one Enter would pick. `PopupList::hover_selects()` turns it on, and `PopUpButton` uses it. It's off by default, because completion and the search popups keep their selection with the keyboard while the mouse rests over them (IntelliJ's lookup doesn't follow the mouse either). Only the two rows involved repaint.
- **Verified:** a test (opening a pop-up button: the chosen option to start, the hovered row selected and repainted, a click chooses it; it fails without the change); a snapshot of the kitchen sink's pop-up open with the mouse on its last option; clippy and tests.

### D-410 · Go, milestone 1: the language (user)

Chris asked for Go next, the first of group 4, with all of it: the language, running, testing and debugging, and a profile. He approved installing gopls (0.24.0) and Delve (1.27.2) on this Mac to verify them. In four milestones; this is the first, `oxide-lang-go`.

- **Grammars:**
  - tree-sitter-go (MIT) for `.go`;
  - go.mod, go.sum (and `go.work.sum`) and go.work by their names. Their parsers are vendored (D-400): tree-sitter-go-mod (`2e88687`), tree-sitter-go-sum (`27816eb`) and tree-sitter-go-work (`949a8a4`, ABI 13, which our tree-sitter still loads). Their crates depend on tree-sitter 0.20, or there is none.
- **Highlighting** in GoLand's colours, curated for the first-match rule. Upstream's query starts with a generic `(identifier) @variable`, which would beat everything after it.
  - Declarations: functions, methods, types, type parameters, constants, struct fields.
  - Calls: built-ins (`len`, `make`, `min`…), methods.
  - Package names as modules; `true`, `false`, `nil` and `iota` as keywords.
  - go.mod and go.work: directives as keywords, module paths as modules, versions as numbers.
- **Structure:** functions, methods and types fold and are symbols (`Greeter`, `Greet()`, `main()`); imports, const and var blocks, and `require`/`replace` blocks fold.
- **gopls:**
  - **Found:** on PATH, in `$GOBIN`, `$GOPATH/bin` or `~/go/bin`, where `go install` puts it and which an app started from the Finder doesn't have on its PATH. Without it, a notification gives `go install golang.org/x/tools/gopls@latest` (D-408).
  - **Root:** the nearest `go.work`, else `go.mod`.
  - **Languages:** go.mod and go.work are sent as `go.mod` and `go.work`.
  - **Settings:** semantic tokens, placeholders, and inlay hints for parameter names, assigned types and composite literal fields.
- **Icon:** OxIDE's own: Go's blue with the speed lines of its logo (IntelliJ Community has no Go icon; GoLand's is GoLand's).
- **Verified:**
  - tests: the grammars and queries load; the vendored parsers read real go.mod, go.sum and go.work files; the Go query's captures (package, type, type parameter, constant, method, built-in, field); the symbols;
  - a snapshot of a temp module with gopls running: `unused declared and not used` underlined and counted in the status bar; inlay hints for types and a parameter name; semantic colours;
  - `cargo fmt --all`, clippy, the workspace tests.
- **Next:** milestone 2, running and tests.

### D-411 · The table's scrollbars work

- **What (Chris):** "The scrollbar doesn't work over the table."
- **Three faults in `TableView` (the scroll view and the tree had none of them):**
  1. **Grabbing the thumb did nothing.** `Scrollbars::press` grabs a thumb and returns no offset (nothing to scroll to yet); the table took that as "not on a bar". So it never entered its bar drag, and the press went to the cells. Only clicking the empty track (paging) worked. Now a press that `hits` a bar is the bar's whether it grabs or pages, as in `ScrollView`.
  2. **The bars never woke for the mouse.** They showed only for 2 s after a scroll. Now, as the scroll view's (D-240), the vertical bar wakes when the mouse is within two bar widths of the right edge, and the horizontal bar near the bottom. Only the bars' tracks repaint when one appears.
  3. **A bar was left drawn after it stopped taking presses.** Nothing repainted the bar when its time ran out, so a thumb stayed on screen that clicks went through. The table now asks for a repaint of each showing bar's track at its hide time (`v_hides_at`/`h_hides_at`). Releasing a thumb repaints it out of its held colour.
- **Verified:** a test (500 rows: the mouse near the right edge, a press on the thumb and a drag scroll the rows and select no cells; it failed before, at (0, 0)); the kitchen sink's table with the mouse at its edge (the bar shows); clippy, `oxide-ui`'s tests and kit-spike's `--verify-partial` (its table steps match).
- **Not verified:** a live drag in a window; the timed hide (a clock the tests can't move).

### D-412 · Go, milestone 2: running and tests

The second of D-410's four milestones.

- **Runnables** (`runnables.rs`, from the parsed functions), as GoLand's gutter:
  - `func main()` in a `package main` file;
  - in a `_test.go` file, each `TestXxx`, `BenchmarkXxx`, `FuzzXxx` and `ExampleXxx`, by the Go tool's own rule (the name after the prefix doesn't start with a lower-case letter: `Test_x` yes, `Testify` no);
  - the `package` line, for all of the package's tests.
- **The Go configuration type** (`run.rs`, ADR 0011): a `go` command line and a working directory.
  - **From the ▶, each in the file's package folder:** `go run .`; `go test -run '^TestX$' .`; for a benchmark `go test -run '^$' -bench '^BenchmarkX$' .`; for the package `go test .`.
  - **Tests:** `-json` is added to a `go test` without it, and test2json's events fill the test runner. Each test's output is kept and given with its result; the `=== RUN`/`--- PASS` lines are the tree's own, so they're dropped. Rerunning chosen tests swaps in a `-run '^(A|B)$'` (subtests run with their test).
  - **Detected** (`go list` in a module): `go run` for each `main` package, then `go test ./...`.
- **Platform:** `TestEvent::Output`, text for the run's console that's no test's. Go's package lines (`ok  example.com/app/greet 0.004s`, `FAIL`) arrive as JSON. Before this, a reader could only drop such a line or let it show raw, and the first snapshot showed the raw JSON.
- **Verified:**
  - tests: runnables (`main`, the four prefixes, the package line, non-tests); each runnable's command; reruns by name with `-json`; test2json events (a pass with its output, a failure, a skip, the package's lines as text, a build error shown as it is); detection from `go list`'s lines;
  - snapshots of a temp module: the ▶ on the package line, a test and a benchmark; Run Context on `TestGreet` made a "TestGreet" configuration and ran `go test -json -run ^TestGreet$ .`: "Tests passed: 1 of 1", ✓ in the tree and the gutter, `PASS` and `ok … 0.004s` as text. The first run stopped on my sample's `b.Loop()` (Go 1.24; this Mac has 1.23.5), and the build error showed with a link to the line;
  - `cargo fmt`, clippy, the workspace tests.
- **Next:** milestone 3, debugging with Delve.

### D-413 · Undo in text inputs; multi-clicks that keep their selection

- **What (Chris):** "Text fields do not allow cmd + z, double clicking and triple clicking select the correct thing, but then immediately reset selection to 0,0 at click index. The same is true of table cell inputs."
- **The reset, found:** the window sends a drag for any movement while a button is held, and a click on macOS usually brings one at (nearly) the same spot. Every field's drag handler extended the selection from its anchor to the pointer by characters. After a double-click, the word shrank to the part before the pointer; after a triple-click, everything became 0 to the click point. The table's cell editor ignored presses in the cell being edited altogether: no caret placement, word or all.
- **Decided: one place for it.** `TextInput::mouse_down(at, pos, clicks, shift)` places the caret (⇧ extends), selects the word or everything, and returns a `MouseSelect`. `TextInput::mouse_drag` extends by the press's unit, as macOS fields do: characters after one click, whole words after two (either way from the word first chosen), everything after three. It ignores movement under 3 px from the press. `TextField`, `SearchField`, `InlineEdit` and the table's cell editor use it; the table keeps its editor's shaped line from drawing to find the byte under a click.
- **Undo:** `TextInput` keeps a history (`TextInput::history`, at most 200 steps): the state before each edit. A run of typing (one character over no selection) or of deleting joins one step, as macOS groups them. Moving the caret or selecting starts a new step. A paste, a cut, a deleted selection, a replaced selection and an IME commit are steps of their own. ⇧⌘Z redoes; a new edit clears what could be redone. `set_text` (the owner's text, not an edit) clears the history, so a field can't be undone into a value its owner replaced. `UNDO` and `REDO` join `TextInput::validates`, and `perform` takes them even with nothing to undo, as it does copying with nothing selected, so ⌘Z in a field never reaches the editor behind it. Every `TextInput` gets this: fields, the search popups, Find Action, inline renames, the table's editor, the tree's speed search. The menu's Undo shows enabled in a field even when there's nothing to undo (`validates` has no state); `History::can_undo` is there if that should change.
- **Verified:** tests:
  - `TextInput`: typing runs, caret moves breaking them, redo, a new edit dropping redo; deletion runs, a replaced selection coming back with its selection; a double-click's word kept through jitter, then dragged by words both ways; a triple-click's drag; a one-click drag by characters;
  - through the tree, as a user does it: a text field's double- and triple-click with a 1 px twitch and the release (the old code shrank the word), then typing and ⌘Z;
  - the table's cell editor: one click places the caret, two select the word (with a twitch), three all, ⌘Z undoes the typing;
  - clippy and the workspace's tests; kit-spike's and ui-spike's `--verify-partial`, 0 differing pixels.
- **Not verified:** a live window with a real trackpad's clicks.

### D-414 · No stop dot on the flat progress bar

- **What (Chris):** "The flat progress bar also has a random blue dot at the end in determinate mode."
- **Decided:** the dot was Material 3's stop indicator (D-406), marking the track's end. On a flat bar it reads as a stray dot, so only the wavy bar draws it now. Revisit if the wavy bar's dot is unwanted too.
- **Verified:** a snapshot of the kitchen sink's variants (flat: none; wavy: still there); the progress bar's tests and clippy.

### D-415 · FadeIn takes twice as long

- **What (Chris):** "double the duration of kit::widgets::FadeIn."
- **Decided:** `fade_in::DURATION` goes from 180 ms to 360 ms; the rise (4 px) and the ease-out stay. It reaches everything that fades in: the agent log's new rows and the kitchen sink's Fade in page. It's still timed redraws of just the row, 8 ms apart, for the 360 ms.
- **Verified:** `FadeIn`'s tests and clippy, and the workspace's tests. One test had "halfway" written as 0.09 s, half the old duration; it now takes half of `DURATION`. (The first commit of this change went in with that test failing; the next fixed it.)

### D-416 · Go, milestone 3: debugging with Delve

The third of D-410's milestones.

- **TCP adapters** (platform):
  - **The problem:** `oxide-dap` spoke to adapters only over standard input and output, and Delve's DAP server (`dlv dap`) only listens on TCP.
  - **The transport:** `oxide_dap::Transport` (`DebugTransport` to languages): `Stdio`, or `Listens`. A listening adapter is started, its standard output read until it says where it listens (the first `host:port` on a line, 10 s at most), then connected to; the rest of its output is drained.
  - **`DebugAdapter`** gains `args` and `transport`; Rust's and Swift's keep stdio.
- **Adapters start in the program's folder** (`launch`'s `cwd`): an adapter that builds what it debugs builds there. Delve runs `go test -c` in its own working directory, and from OxIDE's it found no module, as VS Code's Go extension also found.
- **A failed request says why** (`protocol::error_text`): DAP's structured error (`body.error.format`, its variables filled in) before the short `message`.
  - **Before:** "Failed to launch tests of …".
  - **Now:** "Go version go1.23.5 is too old for this version of Delve (minimum supported version 1.25…)", in the console and the notification.
- **Go's adapter:** Delve, `dlv dap --listen=127.0.0.1:0`, found as gopls is (PATH, `$GOBIN`, `$GOPATH/bin`, `~/go/bin`). Delve builds the program or test binary itself, so the debug plan has no build step:
  - `go run` becomes Delve's `debug` mode (the package or file, and the program's arguments after the targets);
  - `go test` becomes `test` mode, with the test binary's flags (`-run X` as `-test.run X`, `-v`, `-bench`…), and `-tags`/`-ldflags`/`-gcflags`/`-race` as build flags;
  - `./...` and several packages are refused: Delve debugs one.
- **Delve and Go versions:** Delve 1.27.2 (installed per D-410) needs Go 1.25, and this Mac has Go 1.23.5. With Chris's approval to install Delve, I installed 1.24.2, which supports it. The error shown when they don't match is the fix above.
- **Verified:**
  - tests: Delve's launch arguments (debug and test modes, flags, build flags, refusals); addresses read from adapters' lines; structured errors; a real Delve started listening, connected over TCP and answering `initialize`;
  - a snapshot of a temp module: a breakpoint in `TestGreet`, then Debug on it. Delve built the test binary and stopped there, with the goroutine "[Go 34] greet.TestGreet", the stack (`greet.TestGreet:7`, `testing.tRunner`), the variables `t` and `g = greet.Greeter[int] {Name: "Go"}`, and inline values in the editor;
  - `cargo fmt`, clippy, the workspace tests.
- **Next:** milestone 4, the Go profile.

### D-417 · Search fields show a magnifying glass

- **What (Chris):** "Might be worth adding a preceding magnifying glass to the search field."
- **Decided:** a `SearchField` without a leading button draws `icons::general_search` 8 px from its start, the text 6 px after it. It's a sign of what the field is, not a control: no hover, no tooltip, no click (a press there goes to the text). `leading(icon, f)` still puts a button in its place (Find in Files' search history). No way to turn the glass off: nothing needed one.
- **Six fields were faking it:** the Problems and Git log filters, Settings' search, the branches popup, and the Rust and Swift profiles' tool windows passed the magnifier as a leading *button* with a do-nothing callback, so it lit up on hover and said "Recent Searches". They now just get the glass; their text starts 6 px further left than before.
- **Kitchen sink:** the Search field page's lead says so; every search field in it (the sidebar's filter too) has the glass.
- **Verified:** a test (a plain field: no parts, the text after the glass, no part and no tooltip under it; a leading button is a part there); snapshots of the kitchen sink's search field and sidebar filter in Dark and Light; clippy and the workspace's tests (except `oxide-profile-rust`'s doctest, which another session's uncommitted move of `run_cancellable` breaks).
- **Not verified:** the six workbench fields on screen.

### D-418 · Go, milestone 4: the Go profile (modules and workspaces)

The last of D-410's milestones. `oxide-profile-go` is active for a `go.mod` or `go.work`; a file's project is its nearest `go.work`, else `go.mod` (the folder gopls loads).

- **Sync** (a `BackgroundTask`, as Cargo's sync, D-252):
  - **When:** on start, on demand (Sync Go Modules), and when a `go.mod` or `go.work` changes. A change counts only if the file differs from what the last sync read, so a save that changes nothing doesn't sync. Settings ▸ Languages & Frameworks ▸ Go ▸ Go Modules can turn this off.
  - **What it runs:** `go version`; for a workspace, `go work edit -json` (its `use` folders); `go mod edit -json` in each module (path, `go` version, requirements, replacements); then one `go list -find -e -json=… ./app/... ./lib/...`.
  - **Why it's built this way:**
    - `go mod edit -json` parses `go.mod` without loading the module graph.
    - `-find` lists packages without resolving their imports, and `-e` keeps broken ones too.
    - `./...` from a workspace's folder matches nothing ("directory prefix . does not contain modules listed in go.work"), so each module gets its own pattern, and a pattern that matched nothing (an entry without a folder) is skipped.
  - **Caveat:** in a workspace the go tool may write `go.work.sum`, as gopls does.
  - **Steps** go to the Build window's Sync tab, with the module's folder in their titles ("go mod tidy in app", "Reading lib/go.mod").
- **Go Modules tool window** (right, the Cargo window's tree and filter, D-290). It shows:
  - each module with its Go version;
  - its packages by their path within the module (the module's own package by its last part), each marked `command` or `package`, with its name if it differs from its folder's, `· tests`, or why it didn't load;
  - its requirements: version, `· indirect`, and `→` a replacement.

  Enter or a double-click opens a package's first file, or a module's `go.mod`. The window's icon is our own.
- **Go Mod Tidy and Go Mod Download** (actions, in Find Action): `go mod tidy`/`download` in every module, then a sync in the same Build run. File changes they cause don't start a second sync while they run, and afterwards the last-read comparison makes those changes no-ops.
- **`testdata` folders** are test resources (the go tool ignores them).
- **`profile::run_cancellable`** (platform): the cancellable runner that Rust's and Swift's profiles each had a copy of is now shared, and Go uses it too.
- **Verified:**
  - unit tests on recorded `go mod edit`/`go work edit`/`go list` output, the window's rows and filter, and the change check;
  - headless snapshots of a two-module workspace in a temp folder: the tree, and Go Mod Tidy's run in the Build window (version, go.work, tidy in each module, go.mod in each, packages: "2 modules, 4 packages", each step 12–32 ms).
- **Not done:** a module's full build list (`go list -m all` needs the network and every dependency's `go.mod`); vendor folders; dependency nodes opening the module cache. Revisit if GoLand-style library browsing is wanted.

### D-420 · An outlined button, drawn as the split button is

- **What (Chris):** "a variant of the button that only has an outline, no BG change", then: "the outline and BG should look exactly like the split button."
- **Decided:** `Button::outlined()` draws as `SplitButton` (D-392) does: a 1 px `POPUP_BORDER` outline rounded 5 px, `UI_TEXT`, no fill, and nothing changes on hover or press. `default_button` still makes it the default (Return presses it) but doesn't change its look. It keeps the button's focus border (it's focusable; the split button isn't) and its dimmed title when disabled.
- **First try, dropped:** the push button's 4 px corners and border tokens, brightening on hover and press, the default's blue. Chris wanted it to match the split button.
- **Kitchen sink:** an Outlined toggle in the Button playground (`.outlined()` in its code), a gallery row of outlined buttons with a split button at its end to compare, and a Do about when to use one.
- **Also:** `Scene::quads()` in `oxide-render`, so tests can check what was drawn.
- **Verified:** a test (the default and plain, at rest and pressed: one quad, no fill, `POPUP_BORDER`, 1 px, 5 px corners); snapshots of the gallery row in Dark and Light, one hovered, next to a split button.

### D-421 · Split is a button option; buttons get a size

- **What (Chris):** "we should be able to do the split button with any button variant. Also please add a size parameter to the button that encompasses both the normal button size and the split button size."
- **Decided:** `SplitButton` is gone; a split button is a `Button` with `.menu(|cx| ..)`, so it combines with plain, default, outlined, an icon, disabled and either size. `ButtonSize::Regular` is the old push button (14 px sides, at least 72 px wide, the default) and `Compact` the old split button's (8 px sides, as wide as its content); both stay 28 px tall, as both were.
- **Behaviour kept from the split button:** a press on the ▾ calls the menu callback at once; the outlined look doesn't repaint on hover; two virtual buttons to accessibility. **New:** the action fires on release (it fired on press), as every other button's does; ↓ opens the menu from the keyboard; `not_focusable()` keeps the Agents panel's New Session out of the Tab order, as it was.
- **The ▾ on the default's blue** is drawn from round quads in the button's text colour: icons can't be tinted, and the grey chevron vanished on the light theme's blue. An icon before a default button's title has the same problem; that's older and left alone.
- **Migrated:** the Agents panel's New Session (`Button` outlined, Compact, split, not focusable). The kitchen sink's Button page gets Size and Split options and a gallery row per variant (each with an icon, disabled and split); the Split button page uses the same playground with split, outlined and Compact on.
- **Verified:** tests (every variant split: the ▾ press opens the menu and doesn't click, the action clicks on release, ↓ opens the menu, outlined repaints nothing on hover; Regular's 72 px least width, Compact's 6 px less a side, the ▾'s 24 px); snapshots of the gallery and the Split button page in Dark and Light; the IDE's Agents panel (New Session as before; a click on its ▾ opens the agent menu under it).

### D-422 · Rows and columns that drop their lowest-weight children

- **What (Chris):** "a sort of row/column component that allows us to weight the children such that in a scenario where there's not enough room, it removes the lower weight items."
- **Decided:** in the tree's layout, not a widget of its own: any `Panel` can `.drops_by_weight()` (`Panel::weighted_row(gap)` and `weighted_column(gap)` are ready-made: centred across, growing to their parent's size, `min_size` 0 and `overflow: hidden` along their direction so their children can't widen them). A child's weight is the tree's (`tree.set_drop_weight(id, Some(w))`), so any widget can be weighed without wrapping it. When the shown children's lengths, margins and gaps exceed the room inside the padding, the lowest weights go first, the last first among equals, until the rest fit. No weight: never dropped. Children of such a row don't shrink: they're shown whole or not at all.
- **How:** a node's `dropped` flag sits beside `hidden` (owner-set) and works like it for drawing, hit testing, focus order, accessibility and native layers (`Node::gone`); a dropped child that had focus gives it up. After the normal layout, if any container drops by weight: its dropped children are shown again and laid out (to measure them), the lowest are dropped, and it's laid out once more if any went. Without such a container that's a scan of the slots and nothing else; with one, up to two more taffy passes, over what changed.
- **Not done:** dropped items go nowhere (no "»" overflow menu). That's for the owner for now; it can read `tree.is_dropped`. A shrinkable child (an eliding title) that gives up room before anything is dropped isn't supported either.
- **Kitchen sink:** a Weighted row page (Layout): a toolbar of outlined Compact buttons titled with their weights beside an unweighted project name, in 560, 420, 320 or 220 px, with a gap option.
- **Verified:** tests (drop order by weight and position, ties, unweighted children staying, a column, the gap between those left; narrowing drops and widening restores, and focus leaves a dropped button), with `OXIDE_VERIFY_LAYOUT=panic`; snapshots at each room in Dark and Light.

### D-423 · Tool window headers drop controls; a title can be a dropdown

- **What (Chris):** "use this in the project header - first to drop should be select opened file, expand all and collapse all, then new. Try to keep minimise and the 3 dot menu as long as possible. Also - in the case project - the dropdown should be the title itself, rather than one placed next to it. Can you facilitate making the panel title a dropdown so we can align with IntelliJ's project panel?"
- **Controls drop (every tool window):** each header control is now its own one-button `IconBar` in the controls group, which is a weighted row (D-422). It takes what the header leaves: an accessory gives up its room first (its holder shrinks 1000 times as hard; the CSS rule taffy follows takes only that fraction of the overflow when the shrink factors add to under 1, so the group's is 1). Order: `Controls::drop_first` in its order, then the window's other controls (the last first), then Hide, then Options, which stays longest because its menu also has Hide. Project's `drop_first`: Select Opened File, Expand All, Collapse All, New. Options' menu now opens under its own button (each button's frame, not a 28 px stride).
- **Refines D-422:** in a row that drops by weight, only *weighted* children are kept from shrinking. Unweighted ones keep their own style, so one that can shrink gives up its room before anything's dropped.
- **Title as a dropdown:** `ToolWindow::title_widget` builds the title in place of the bold label (every tool window definition got `title_widget: None`). `PopUpButton::heading(size)` is a flat pop-up as a title: bold at `size` in the text colour, a ▾, the text where a plain title's would be (−5 px margin, so the hover tint reaches past it). With one option it's just a title (no ▾, tint or list; a heading to accessibility). Project's title is that, offering "Project" (the files; was "Files") and the active profiles' views (Xcode's navigator, D-337); the "Files ▾" accessory beside it is gone.
- **Verified:** a workbench test (a Project-like window narrowed 2 px at a time drops Select Opened File, Expand All, Collapse All, New, Hide, Options in that order, keeps the title, and widened brings them all back; the title widget stands in for the label); the existing controls and accessory tests; `OXIDE_VERIFY_LAYOUT=panic`; a snapshot of the IDE's Project header hovered at its usual width.
- **Not verified:** narrowed on screen (a snapshot doesn't take an edited panel width from the saved state, so only the test narrows it); the title dropdown with a second view on screen (needs an Xcode project).

### D-424 · Lua, Terraform/HCL and Nix

Three languages from PLAN.md §2.16 group 4 (Chris: "Let's do Lua, TF, Nix next"). There are no profiles yet. Each uses a crates.io grammar that depends only on `tree-sitter-language` (D-072), so nothing is vendored.

**Lua (`oxide-lang-lua`, tree-sitter-lua 0.5, MIT)**
- **Query:** upstream's, reordered for first-match. LuaLS's `---` annotations count as doc comments. `nil`, `true`, `false`, `and`/`or`/`not` and `self` take the keyword colour. `<const>`/`<close>` are annotations. Definitions cover `M.f`, `obj:f`, `local function` and `x = function`. Built-ins, method calls and fields are coloured.
- **Injection:** `ffi.cdef [[ … ]]` strings are highlighted as C.
- **Structure:** functions are symbols (`M.greet()`). Blocks and tables fold. Comments are `--` and `--[[ ]]`.
- **Files:** scripts are recognised by `#!` `lua`/`luajit`, plus `.rockspec` and `.luacheckrc`.
- **Server:** LuaLS (`lua-language-server`), rooted at the nearest `.luarc.json(c)`, else the repository. It isn't on npm, so a missing one gets an install hint.

**HCL, Terraform and OpenTofu (`oxide-lang-hcl`, tree-sitter-hcl 1.1, Apache-2.0)**
- **Grammar:** the crate exports only the plain HCL grammar, not upstream's Terraform dialect. HCL parses `.tf` files fine.
- **Query:** our own, since upstream ships none:
  - a block's type is a keyword and its labels are strings;
  - attributes and object keys are properties;
  - functions are coloured;
  - Terraform's named values (`var`, `local`, `module`, `data`, `each`, `count`, `path`, `self`, `terraform`) are keywords;
  - only a string's text is string-coloured, so what's interpolated keeps its own colours, with `${ }`/`%{ }` in the keyword colour.
- **Structure:** blocks are symbols and sticky headers, labelled by their header (`resource "aws_instance" "web"`).
- **Files:** `.tf`, `.tfvars`, `.tofu`, `.hcl`, `.nomad`, plus `.terraformrc`/`terraform.rc` by name.
- **Icons:** our own (Terraform's and plain HCL's).
- **Server:** terraform-ls (`serve`) for `.tf` and `.tfvars` (`terraform-vars`), with an install hint. OpenTofu's `tofu-ls` isn't wired in.

**Nix (`oxide-lang-nix`, tree-sitter-nix 0.3, MIT)**
- **Query:** upstream's, reordered, and without its generic identifier captures:
  - attribute names (bindings, `inherit`, selections) are properties;
  - applied functions and built-ins are coloured;
  - `true`/`false`/`null` and `...` take the keyword colour;
  - paths and URIs are strings;
  - `${ }` takes the keyword colour.
- **Injections (upstream's, kept):** Bash in phases and hooks, `writeShellScript(Bin)`, `runCommand*` and `writeShellApplication`'s `text`. Upstream's comment-named injection (`/* lang */ '' … ''`) was dropped: its capture is the comment's whole text, not a language name.
- **Structure:** sets, `let`s, lists and formals fold, and bindings are sticky headers. Bindings aren't symbols: with no name field, their label would be the whole first line.
- **Server:** nil, else nixd, found on PATH or in Nix's profiles (`~/.nix-profile/bin`, `/etc/profiles/per-user/$USER/bin`, `/run/current-system/sw/bin`, the default profile). The install hint is `nix profile install`.

**Verified**
- Unit tests: grammars and queries load, highlights on samples, Lua's and HCL's symbols.
- Headless snapshots of a sample of each in a temp folder: colours as intended, `ffi.cdef` as C, a Nix `buildPhase` as Bash, and each missing server's hint shown.
- None of the three servers is installed here (LuaLS, terraform-ls, nil and nixd are all absent), so **they weren't run**.

### D-425 · No stop dot on the wavy progress bar either

- **What (Chris):** "In determinate mode, with the sinoid wave progress bar - there's a blue dot at the end of the progress bar."
- **Decided:** the wavy bar loses Material's stop dot too, as the flat one did (D-414): on both it read as a stray dot. Nothing marks the track's end now.
- **Verified:** the progress tests; snapshots of the kitchen sink's Progress bar page, wavy and determinate, in Dark and Light.

### D-426 · Header controls fade; IntelliJ's New menu

- **What (Chris):** "when hovering over panels and revealing the top right controls please make that fade in/out"; "for project, let's improve the new button by both adding a divider, adding the corner arrow to show it's a dropdown, and improving the new menu to look more like this" (a recording of IntelliJ's Project ▸ + menu).
- **Fade:** a tool window's header controls are a `Fade` (new, reusable): opacity eased (smoothstep) to 1 or 0 over 150 ms from where it is, drawn as one image while fading. Hidden once faded out (the workbench's `will_draw` hides those in `controls_fading`), so the room goes back to an accessory as before.
- **New button:** `Controls::menus` (the corner triangle, `IconBar::menu_mark`: a 4 px right triangle of device-pixel rows in `UI_TEXT_SECONDARY` at the button's bottom right) and `Controls::divider_after` (a 1 × 16 px `LINE` between 3 px margins, weighted as its control so it drops with it, just before it). A menu opened from a header control goes under its button (`menu_anchor`).
- **New menu:** `ContextMenu::searchable` ("Search file type"): typing filters (keys or an input method's commit), first match lit. Rows: File and Directory, a separator, then every language's `LanguageContributions::new_files` (a title and extension; new) sorted by title, each with the language's icon for that extension. 30 languages declare theirs where IntelliJ has one (Rust File, Python File, JavaScript and TypeScript File, Stylesheet, Shell Script, C, C++ and header, WGSL and GLSL Shader, Vue and Svelte Component…); the rest `Vec::new()`. A kind's name prompt ("New Rust File") adds the extension if it's missing.
- **Not done:** IntelliJ's ordering by relevance (its own language first); ours is alphabetical. Scratch files and profile-made kinds (Cargo Crate, Rust Module) don't exist yet.
- **Verified:** tests (the menu's search; fade in on focus, out on leaving, hidden only once faded; a typed name's extension added once); snapshots of the header (+ with its triangle and divider, matching the recording) and of the menu, whole and filtered by "scri".

### D-427 · Every popup in a native window of its own (user)

- **What (Chris):** "Let's allow context menus and popovers in general to appear outside of the IDE window, like the find in files dialog." Asked how, Chris chose **always a native window** (over "a window only when it doesn't fit" and "context menus only").
- **Decided:** every overlay of the main window's tree except window-filling ones (`Placement::Fill`: modal dialogs, the dock preview) is shown in a borderless native window (`WindowStyle::Overlay`), placed within the screen's visible area instead of the window. The overlay stays a widget of the main tree, so no popup's code changed: `KitWindow` opens, moves and closes a window per overlay after each main paint, paints the overlay's subtree into it at its origin (`Scene::set_origin`, new; `WidgetTree::paint_overlay`), and hands its mouse events to the main window's handling in the main window's px. The main paint skips them and marks those its damage reaches (`overlay_dirty`).
- **macOS:** the window must never become key or main, or the IDE's window would lose the keys, its input method and its active title bar (and the workbench would see the window lose focus). winit's window class answers yes to both for every window; a dynamic subclass swapped onto the overlay's window tripped an AppKit assertion (`NSDP_getComputedPropertyValue`, its per-class property cache), so instead winit's class's two methods are replaced, once, with ones answering no for windows on an overlay list (yes otherwise, as winit did). It's a child window of the IDE's (moves and hides with it); a tracking area brings mouse moves to it though it isn't key (AppKit sends those to the key window only); clicks reach it (winit accepts the first mouse). See-through overlays (tooltips, expansions) let the mouse through. Its close gives no focus back (it took none).
- **Found on the way:** a newly shown window's surface reads as occluded for a moment, and a secondary window's frame then just returned, so the overlay drew nothing until something else repainted it; it's now retried every 50 ms for up to a second. `paint_line`'s glyph clip test compared the unmoved x with the moved clip, dropping all the text of an overlay with a clip (the run configuration list).
- **Kept as they were:** headless runs (snapshots, tests) keep overlays in the window, as does `OXIDE_OVERLAY_WINDOWS=0`; `=1` puts them in windows headless too (each written to `-window-<id>.png`). Secondary windows' own overlays (Find in Files' lists) stay inside them.
- **Cost:** each popup opening makes a native window and surface (Chris accepted this over windows only when needed). Idle stays idle: an overlay window paints only when marked or for the first second's retries.
- **Verified:** tests (the scene's origin; an overlay placed past the window's edge within the screen, left out of the window's paint, marked by damage, painted at its origin; back in the window when off). Live on macOS: the New menu opened past the IDE window's right edge in its own window with the system shadow (`screencapture -l` of its window id); a mouse move posted to the process lit its row; one real click (pointer put back after) chose Rust File and opened the name prompt in a window of its own. Headless with `=1`: the New menu, the run configuration list, a submenu beside its menu and a tooltip, each in its own window image. All three `--verify-partial` runs and the workspace's tests.
- **Not verified:** other platforms (Windows, Linux: the same code without the macOS key handling, untested); typing in a searchable menu or a prompt live (keys stay with the IDE's window, as in the tests); a menu at a display's edge across two displays.

### D-428 · The Git window as RustRover's: branches, Console, Worktrees

- **What (Chris):** "let's work on that Git panel. I want it to align with RustRover's" (a picture of RustRover's Git window on this repository). Asked how far to go, Chris chose all three tabs now: Log, Console and Worktrees.
- **Header tabs:** Log (fixed: `TabItem::fixed`, new), Console and Worktrees (closable; Show Git Console and Show Git Worktrees, in Find Action, reopen them). Each tab is a page of the window.
- **Log page:** a vertical toolbar, then three panes in splits (branches 240 px, details 320 px, changes over details):
  - **Branches pane** (`git_branches`): HEAD (Current Branch), Local and Remote from the Branches popup's rows (D-318) with its actions, recent branches and tags left out; folders by prefix; the current branch's icon, stars for favorites, ↙ behind (blue) and ↗ ahead (green); Remote open by default; a "Branch or tag" field. Clicking a branch sets the Branch filter; its right-click menu is the popup's submenu. The toolbar: Hide/Show Branches, New Branch…, Update Selected, Delete Branch (not the current one), Compare with Current, Fetch, Mark/Unmark as Favorite, Navigate Log to Branch Head, Expand and Collapse All. Operations go to the workbench as the popup's `Outcome`s.
  - **Filters:** Text or hash with `.*` (a regular expression: the `regex` crate locally, `git log -E` for the whole history, an author escaped) and `Cc` (match case: no `-i`); Branch, User, Date and Paths menus titled plainly when All ("Branch: main" when chosen). Paths became a menu of the repository's top folders (it was a comma-separated field). Refresh and Show Details on the right.
  - **Rows:** 13 px text; dates within the hour as `Moments ago` / `N minutes ago` (then as before); labels as the ref's icon and name in grey, HEAD's branch bold (they were coloured pills); HEAD's commit a ring.
  - **Details:** `Details` split in two parts: the changed files ("Select commit to view changes" with none; a Show Diff button), and the message and author ("Commit details").
- **Console** (`oxide_git::console`, new): every command `cli` runs (`git`, `git_raw`, `clone`), with its time, folder, command and output (16 KB each), the last 500, for the session; failures in the error colour; it follows the end while scrolled there; Clear All. Reads through gix don't run `git` and aren't there. The branch list read after each status (`git for-each-ref`, `git_unlogged`) is left out: in a busy repository (this one, with another session building) it ran eight times a second and buried everything else; in a quiet one, once in five seconds.
- **Worktrees** (`oxide_git::worktree::list`, `git worktree list --porcelain`, on the reader thread): folder, branch (or detached), commit; main, locked and missing marked. New Worktree… asks for a branch and runs `git worktree add -b <branch> ../<repo>-<branch>`; Remove runs `git worktree remove` (not the main one; git refuses a dirty one); Open in New Window (and double-click, Enter) opens it as a project; the list refreshes after either.
- **Not done:** RustRover's sort toggle, cherry-pick and the details' Revert; the changes pane is a flat list, not a tree by folder; the commit details don't list the branches containing it; the Console doesn't select or copy text.
- **Verified:** tests (the pane's rows and toolbar; the console's lines and record; worktree listing and rows; the filter's regex and case, here and in `git log`); snapshots of the window on this repository (each tab, a branch clicked filtering the log, a commit selected filling both panes), with `OXIDE_VERIFY_LAYOUT=1`; the workspace's tests, clippy, and the kit-spike and ui-spike `--verify-partial` runs.
- **Not verified:** New Worktree, Remove and Open live (they run git and open a window; not run against this repository); the toolbar's branch operations beyond their tests (they reuse the popup's).

### D-429 · Scrollbars fade in and out

- **What (Chris):** "Please ensure that when a scrollbar autohides/shows, it fades out/in."
- **Decided:** in `Scrollbars`, so every widget with them (scroll views, trees, tables, the terminal, Find in Files, the editor's horizontal bar) fades without changes: a bar that appears fades in over 150 ms (smoothstep) from when it's woken; when its linger ends it stays drawn, fading out over 150 ms, then goes. Woken while fading out, it turns back from the opacity it has. A held thumb is opaque.
- **Repaints:** owners already repaint a bar's strip at `v_hides_at`/`h_hides_at`; those now return the next frame (8 ms) while it fades, the start of its fade out while it rests, and nothing once it's gone, so a fade repaints only the strip and idle costs nothing.
- **Verifiers:** under `focus::set_instant` (the spikes' `--verify-partial`), fades are instant, as the focus border's: with them, a partial frame and the full one it's compared with caught the thumb at different opacities (kit-spike: 6,252 differing pixels in its column).
- **Verified:** tests (the opacity in and out, the repaints asked for, turning back mid-fade); a snapshot shown 400 ms after a scroll and gone after 2.3 s; all three `--verify-partial` runs; the workspace's tests.
- **Not verified:** the fade's look mid-way on screen (snapshots can't hit a 150 ms window reliably).

### D-430 · Motion tokens, and a Motion page in the style guide

- **What (Chris):** "add a section to the ui kitchen sink foundations section about motion and state durations and easings/spring configs. If these are not already tokenised, tokenise them and make sure that those tokens are used throughout the application."
- **Found:** none were tokens. Some 30 numbers lived as local constants or inline formulas across `oxide-ui`, the editor, the terminal and the workbench: four copies of the caret's 500 ms blink, three of the cubic ease-out, three of the in-out cubic, two of smoothstep, and three frame intervals in eleven places.
- **Decided:** `theme::motion` (Rust constants, not theme TOML: motion doesn't change with Dark or Light). Durations are named by role (what moves), not a bare scale, so two roles sharing a value today can part tomorrow: transitions, delays and lingers, loops, frames. `Easing` (Linear, OutCubic, InOutCubic, Smooth) with roles `EASE_RESPOND`, `EASE_TRAVEL`, `EASE_FADE`; `SpringConfig` (`SPRING_SLIDE`, stiffness 900) and `MomentumConfig` (`MOMENTUM_WHEEL` 18/s × 1.5, `MOMENTUM_FLICK` 4/s); `CATALOGUE` for the guide. `set_instant` moved here from `focus` (which forwards to it): it's every animation's switch.
- **No timing changed.** Every animation now reads its value from the tokens (local names kept where they read well): focus border, scrollbars, `Fade`, `FadeIn`, the segmented control, the progress bar, tabs (their settling and spinner), shimmer, tooltips, carets (text field, search field, inline edit, editor), the editor's hover delay and gutter fades, the terminal's caret (its 530 ms kept as `TERMINAL_BLINK`), the hover popup's grace, the status bar's activity (its 1.4 s sweep as `STATUS_SWEEP`), the window zoom, the split spring, the wheel and flick momentum.
- **Left out on purpose:** debounces, polling and I/O timeouts (the watcher's quiet period, analysis pushes, retries); the double-click interval; the diff connectors' and shimmer's spatial smoothsteps (shapes, not motion).
- **Kitchen sink:** Foundations ▸ Motion: each duration by group with its value, easing and use; transitions and loops play (a dot crossing a track over the token's time with its easing; TAB_SETTLE's exponential approach) once when shown and again on hover, so the page doesn't keep the window busy; the four easings plotted with a marker running along; the slide spring's step response and both momentums' decay, with their numbers (the spring settles in about 220 ms).
- **CLAUDE.md:** a rule: motion comes from tokens.
- **Verified:** tests (the easings, the spring's damping and settling, the guide's durations); the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`; all three `--verify-partial` runs; snapshots of the page in Dark and Light.

### D-431 · A Documentation window, and the docs for agents (user)

- **What (Chris):** "a documentation window that will provide comprehensive documentation of the IDE … available to agents so we can have people ask their Claude Code … questions about the IDE … pursue [the UI Kitchen Sink's] style of window." Chris chose: agents reach the docs both inside the IDE and through a stdio server (`oxide mcp`); the docs are for users and plugin authors; the window is a secondary window in the IDE.
- **One source** (`oxide_workbench::docs`): pages are Markdown with front matter (`id`, `title`, `group`, `order`, `summary`).
  - **Platform pages** (25, `oxide-workbench/src/docs/pages/`) name no language or tool. A test checks this, plus their groups, unique ids and links.
  - **Contributed pages:** languages through `LanguageContributions::docs` (none yet); profiles through `LanguageProfile::docs()` (Rust, TypeScript, Swift, Go: whether or not the project chose them); agents through their crate (`oxide_agent_claude::docs()`: Claude Code in the chat, and `claude mcp add … oxide mcp`).
  - **Added by the app:** the plugin guide (`docs/plugins.md`, its links into the repository made plain text) and the WIT interface.
  - **Generated** from the registries (`docs::reference`), so they can't go stale: every action with its keys and id, every setting by Settings page, every language (files, server, debugging, run types, previews), every run configuration type.
  - A later page with the same id replaces an earlier one.
- **Keys are never typed:** pages write `{{action:id}}` (title and shortcut) or `{{keys:id}}`. These are filled from the keymap in effect, so a user's override shows. The docs are built again when the actions, the overrides or the pages change (in `keymap`, the delegate hook that sees the final keymap). Profiles' actions and tool windows are added to the table whichever profile is active. A test of the app's assembled set fails on any id that names no action; it caught three, which were fixed.
- **Search** is by section (`##`/`###`): every word asked must appear; a heading counts 5, the page's title and summary 3, and mentions up to 4. Prefixes of 3 or more letters and plurals count half. The snippet is the line with the most of the rarest words. The window's filter and `docs_search` share it.
- **The window** (`docs::window`, Help ▸ OxIDE Documentation, `ide.documentation`, no default keys) is a titled secondary window, zoomable, remembered (`ws.windows["docs"]`), laid out as the kitchen sink:
  - the sidebar holds the brand, a search field and the pages by group; the bar holds the page's path, Back/Forward (⌘[ ⌘]) and Copy as Markdown;
  - the page shows its group, title and summary, then the body as a `DocPopup` document (code coloured by the syntax layer), then Previous/Next cards; the start page adds a card per group;
  - typing in the search narrows the sidebar and lists matching sections with their lines, and Enter opens the first; ⌘F focuses the search and ⌘W closes the window;
  - links: `doc:id#section` opens the page and scrolls to the heading (`DocPopup::heading_top`, once laid out; a 1 px timed main repaint polls up to 30 times), `action:id` performs the action, and other links open in the browser.
- **Agents:**
  - **Inside the IDE:** the `oxide` MCP-over-ACP server (D-368) gains `docs_search`, `docs_read` (a page, or `page#section`) and `docs_list`, and its instructions say to use them for questions about OxIDE.
  - **Outside the IDE:** `oxide mcp` serves the same three tools over stdio (newline-delimited JSON-RPC). It answers in the client's MCP revision if it knows it (2024-11-05 to 2025-11-25), else the newest; only tools are offered. It serves what the IDE last wrote to `<data>/docs.json` (written off the UI thread when the docs are built, only when changed, never by snapshots or tests), read again when that file changes. Before the IDE has run, it builds the docs itself with the default keys (`install_builtin`, split out of `Workbench::install`; without tool windows' keys).
  - `{{oxide}}` in pages is the running binary's path, so the setup command shown is the one for that copy.
- **Library:** the kitchen sink's `Prose` and `NavItem` moved into `oxide-ui` (D-399 said `Prose` was the start of a library widget), each with a kitchen sink page. `DocPopup::on_link` and `heading_top`, `doc_popup::anchor_of`, and `ScrollView::set_offset_y` were added.
- **Content:** four agents wrote the pages from `workbench.md`, the decision log and the code, under one brief (checked against the code, placeholders only, no internals). I wrote the start page and the agents page and reviewed theirs. The writers flagged what they couldn't verify (e.g. `oxide <folder>` from the app bundle, a profile's TypeScript runtime setting, Swift previews' typing); those claims were left out or kept general.
- **Measured** (M4 Max, release): 36 pages, 247 KB of Markdown. Making the contributed pages takes 1.8 ms at startup; building the set (placeholders, sections, search words) takes 3.4 ms once on the first frame and again only when its inputs change; a search takes 0.3 ms.
- **Verified:**
  - tests: front matter, placeholders, sections, ordering, search, agents' Markdown, export; the platform pages' links and neutrality; every placeholder and link in the assembled set against the real actions; the MCP server's answers; the window opened by its action, with links, anchors, Back/Forward, search and Enter, an `action:` link and ⌘W, plus a keymap override reaching the docs;
  - headless snapshots of the window (start page, search results, Enter to a section scrolled to its heading, the actions reference) and of the two new kitchen sink pages in Dark and Light with `OXIDE_VERIFY_LAYOUT=1`;
  - `oxide mcp` driven over stdio (initialize, tools/list, a search, a section read).
- **Not verified:**
  - a live window: dragging by the sidebar's top and bar, and resizing;
  - Claude Code itself running `claude mcp add` with this server (only the protocol exchange was driven by hand);
  - the window in the Light theme in the IDE (its widgets use theme tokens, and the kitchen sink's Light pages were checked);
  - one early snapshot didn't include the window; three runs since did, so I couldn't reproduce it.
- **Revisit:** plugins contributing pages (a `docs/` folder in the manifest); docs for agents other than Claude Code; a "?" link from features to their page (`show_docs(tree, Some("git#branches"))` exists for it); search with stemming if questions miss.

### D-432 · Small and dark text fields

- **What (Chris):** "add a \"small\" variant of the text input, and a \"dark\" variant", with a screenshot of RustRover's Git log "Branch or tag" filter to match.
- **Decided:** two builders on both `TextField` and `SearchField`, combinable: `.small()` and `.dark()`. Two flags rather than a size enum and a style enum: there is one alternative of each, and a builder reads as the other options do (`bare()`, `multiline()`).
  - **Small:** `SearchField` 26 px (from 30), the screenshot's height; `TextField` 24 px a line (from 28), the same 4 px less. The font, padding and icons stay; only the height (and so the text's centring) changes.
  - **Dark:** new tokens `field.dark_background` (`ui.dialog`: `#191a1c` dark, `#f7f8f9` light) and `field.dark_border` (`ui.border_strong`: `#40434a` dark, `#d1d3d9` light), both measured from the screenshot. Focused, the border is the usual 2 px blue (D-276). In Light the field is a recessed light grey: "dark" names the look in the dark theme.
- **Not changed:** the Git log's "Branch or tag" still uses the regular field; switching it is left to Chris.
- **Kitchen sink:** Size and Look options on both pages' playgrounds (with the code they make), a "Small, dark, and both" row of text fields and a small dark "Branch or tag" search field.
- **Verified:** snapshots of both pages; the workspace's tests and clippy.

### D-433 · The Git window's lines, its branches as a tree, the message in mono

- **What (Chris):** on the Git window: the splits' lines too light ("they should match the build panels split borders - as a rule they should be that colour"); a `SHELL` hairline under the panel's title and on the right of the toolbar; the branches pane didn't use the tree component (no rounded highlight, no indent guides); a hairline on scroll under the log's header and over the changes; the log's rows with the rounded selection; the commit's message in a mono font, and not cut off.
- **Splits:** `SplitOptions::line` is a `theme::Paint` (it was a `Color` taken at build, so a theme switch never reached it) and `theme::SHELL` by default, the Build window's. Only the Git window used the old default (`BORDER`); the editor's splits and the Settings sidebar still ask for `BORDER` themselves.
- **Hairlines:** under the window's header (all three pages) and between the toolbar and the panes (`build::hairline`, now shared). `ScrollView::set_top_hairline` (new): a `SHELL` line along its top while scrolled down; its device pixel's row is left out of the blit (the line would ride along) and repainted on each scroll. On for the log and the changes.
- **Branches:** the pane is a `TreeView` (`git_branches::BranchPane`, the model; `view` and `sync_view`), so it draws, scrolls, searches and keys as the other tool windows' trees and gets their settings (indent guides) through the workbench's walk of tool windows. Every group and folder is built (the view opens and closes them; Local and Remote open at first, everything while searching); ↙/↗ counts are detail columns in the link and added colours; the selection kept by key across rebuilds. `TreeView::on_select` (new) tells it the node a click, keys or assistive technology selected, to filter the log; selections made in code don't call it. The right-click menu finds its node by path.
- **Changes as a tree** (Chris: "also please use the tree component for the changes"): the selected commit's files are a `TreeView` by folder, as RustRover's (`log::changes_tree`): a folder holding only one folder joined with it (`crates/oxide-git/src`), folders before files, each file in its status colour with its icon, every folder open, from the top for each commit. Enter or a double-click on a file (`on_open`), or Show Diff on the selection, opens its diff in the commit; folders open and close. The tree scrolls itself, so the hairline over it is a 1 px line under Show Diff that the window's `sync` turns on while the tree's scrolled (a `TreeView`'s own hairline needs a header laid over its inset). The placeholder ("Select commit to view changes") shows until a commit's files come. D-428's "the changes pane is a flat list" is done.
- **Log and details:** the log's selection is a tree's (`TREE_SELECTION`/`_INACTIVE`, inset 4 px, rounded 4). The message is one block in the editor's font (12 px, 1.5 line height, the subject bold) wrapped to the pane, the author's line under it, measured for the width laid out (it was a line per message line at a guessed height, cut at the pane's edge).
- **Verified:** tests (`on_select` for clicks and keys, not for `select`; the hairline's row out of the blit and drawn only once scrolled; the pane's tree, folders, counts, open groups and built only on a change; the changes' tree by folder, its diffs, the placeholder until files come, the hairline once scrolled, in the window built headless); the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`; clippy; kit-spike `--verify-partial`; snapshots of the Git window on this repository (the hairlines, the tree with its rounded selection, a selected commit's message wrapped in mono, the log scrolled under its hairline, a commit's changes as a tree).
- **Not verified:** the scroll hairline in a `--verify-partial` run (no verifier has a scroll view with it; the unit test checks the blit's rect); indent guides in the pane seen on screen (the setting is off in snapshots; the workbench's walk reaches any `TreeView` in a tool window); live use; the changes tree scrolled in a snapshot (the pane is about 35 px tall at the snapshot's size; the headless test scrolls it).
- **Noticed, not changed:** a commit whose labels fill the subject column shows no subject at all (the labels win; the merge commit at the top of this branch's log).

### D-434 · The Git window's small dark fields, the branches' scroll hairline, an icon bar's small hover

- **What (Chris):** on the Git window: the search fields in the "small" and "dark" variants (D-432); the "hairline on scroll" (D-433) on the branches pane's top bar; a variant of the icon bar whose hover background is smaller, with a screenshot of RustRover's Git log toolbar.
- **Fields:** "Branch or tag" and "Text or hash" are `.small().dark()`. They're the Git window's only search fields; the Branches popup's search isn't the Git window and stays as it was.
- **Hairline:** a 1 px row under the "Branch or tag" bar, `SHELL` while the branches' `TreeView` is scrolled, clear otherwise: the changes' mechanism (D-433), now shared as `log::hairline_slot` and `log::sync_scroll_line`. The tree scrolls itself (no `ScrollView`), so `ScrollView::set_top_hairline` doesn't apply.
- **Icon bar:** `IconBar::small_hover()`: the hover and pressed fills are 20 px squares (measured from the screenshot, at 1×) centred on the 16 px icon, not the 26 px button; the buttons' size, spacing and hit areas stay, and so does the menu triangle's place (it falls inside the smaller fill). A builder flag like `vertical()` rather than a size enum: one alternative. The Git window's side toolbar uses it. Kitchen sink: a Hover (Button / Small) option on the Icon bar playground, and a small-hover row.
- **Verified:** tests (the fill's rect; the branches' hairline only while their tree is scrolled, gone back at the top); a snapshot of the Git window on this repository: both fields 26 px and dark, the branches scrolled with the `#26282b` line under the field (absent unscrolled, read from the PNG's pixels), the New Branch… button hovered with the 20 px fill.
- **Not verified:** live use.

### D-435 · A dragged stripe button's animated slot

- **What (Chris):** "When dragging a panel, please remove the existing icon whilst dragging and do the same thing as with tabs, where there's an indicator of where it will be dropped and is animated." The indicator moves only within its group; going to another group it scales and fades out in the old one and in at the new, so it never jumps across the window. Asked, Chris said the icon to go is the one left in the stripe (dragging Agent Sessions showed two: the stripe's and the pointer's); the one under the pointer and the tinted dock area stay.
- **The icon left behind:** the drag hid the button, but `sync_available` (run on wakes for windows whose availability changes, Agent Sessions among them) showed it again. It now leaves the dragged button alone.
- **The slot:** the gap is `stripe::StripeSlot`, a rounded rect the size of a button's highlight in a new token `stripe.drop_slot`: recessed, as a dragged tab's slot is in its bar (D-344). The stripe is `SHELL`, so the tab slot's `SHELL` would be invisible there. Dark: `ui.background`; Light: `#0000001a`.
- **Motion:** `stripe::Glide` slides a stripe item to where layout puts it, from where it was drawn, with the tabs' settle (`motion::TAB_SETTLE`, exponential, as D-344). It's on for every stripe button during a drag (so they slide aside) and always for the slot. Their `overdraw` is the slide's reach (48 px) only while on. Into a new group (or back onto a stripe) the slot grows in (scale 0.5 → 1, fading in, `motion::FADE` with `EASE_FADE`) without sliding. The group it left keeps a `StripeSlot::leaving`, placed absolutely where the gap was and under the buttons, shrinking and fading out as the buttons close up. Finished ones are removed at the next group change and every one on the drop. `motion::instant()` makes it all immediate.
- **Fixed on the way (it was there before):** `drop_slot` counted hidden buttons by their frames (laid out at the stripe's top), so on the right stripe, which holds hidden windows, a button dragged anywhere in the top group went to its end. Its place is now found among the visible buttons, still counted among all (as `place_gap` and `move_to_slot` count).
- **Verified:** a test (the dragged button stays hidden through `sync_available`; a move within a group leaves no slot behind; to the other stripe one is left, not counted as a button; the drop clears both); the existing drag tests; snapshots of a temp project dragging Agent Sessions: its stripe place empty; up past Rust in its group, frames at about 40 ms apart with the slot and the button sliding past each other; to the left stripe, the right's slot shrinking and fading (`#1c1d1f` → `#202124`, 24 → 20 px tall) as the left's grows in.
- **Not verified:** live use (the frames are read from snapshots timed by `OXIDE_SNAPSHOT_WAIT`).

### D-436 · The Git log's filters as RustRover's, and its graph's padding

- **What (Chris):** a screen recording of RustRover's Git log: the graph needs left padding so the selection's rounded rect doesn't touch it; the filter buttons have no hover background, only a text colour change; the filters' popovers should match RustRover's. Asked how far to go, Chris chose the menus and the Select… dialogs.
- **Graph:** the first lane's centre is 18 px from the log's left (was 10): a dot cleared the selection's edge (inset 4 px) by about a pixel.
- **Buttons:** `PopUpButton::text_hover()` (kit): flat, muted at rest, bright when hovered or open, no tint. `on_open(f)` opens the owner's menu instead of the option list. The button's title says what's set (`Branch: main`, `User: me, Ann`, `Paths: crates +2`).
- **Menus** (`log_filters`, from the recording), each a `ContextMenu` with a footer, "Press ⌫ to clear the filter" (`ContextMenu::footer`; `on_delete` makes ⌫/⌦ choose the clear):
  - Branch: Select…, Favorites (filters to every starred branch), HEAD and the starred branches with stars, a separator, Local and each remote (`origin/…`) as submenus, favourites starred there too. HEAD is always listed, starred, as in the recording.
  - User: Select…, me. Date: Select…, Last 24 hours, Last 7 days (the 30 days choice went; RustRover hasn't it). Paths: Select…, Select in Tree….
- **Several values:** `Filter` holds branches, users and paths as lists, "me", and a `Since::Range` of days; `LogQuery` gains `branches`, `users` (several `--author`s, which git ORs), `me` (resolved on git's thread with `git config user.name`; none set finds nothing) and `until`. Locally, until git answers, branches' reach is joined and HEAD resolved; "me" waits for git, as paths do.
- **Dialogs** (the kit's `Dialog` with a form): Select… is a field of values separated by commas, the known ones matching the last value listed under it (a click puts one in, ready for the next), refreshed by the log's sync whenever the field's text changes (the list's own callback can't reach the list). Date's Select… is a period, From and To as `YYYY-MM-DD` (local days, both ends included; either empty). Select in Tree… is "Select Paths to Filter by": a `TreeView::checkable()` (new: `Toggle`'s box before each icon, a click or Space) over the repository, read a level at a time (`FileTree::scan_shallow`, new). The first try scanned the whole repository on the UI thread; with this one's `target/` that held the window long enough to lose the clicks after it, so the scan is now shallow. The filter's paths come checked, their folders read down to them. Not as RustRover: the dialogs are in-window overlays, not windows; RustRover's Select… completes in a popup under the field rather than in a list, and its date chooser has calendars.
- **Verified:** tests (the menus' rows and what each does; the titles; values split, completed and suggested; days parsed; the filters' local matching with several branches, HEAD, several users and periods; git's search with two branches, two authors, until and "me"; Select in Tree… checking a path by a click and coming with a nested one checked); snapshots on this repository (the Branch menu with its stars, submenus and footer; the Paths menu with its button lit by its text; Select Branches narrowing to "ph", and dropping HEAD from the list once it's put in; Select Period; Select Paths to Filter by with crates checked and opened; the log filtered to main under "Branch: main"; the graph's dots clear of the selection).
- **Not verified:** live use; the menus in their own windows (`OXIDE_OVERLAY_WINDOWS`).

### D-437 · Close buttons revealed on hover; a gap in the branches' counts

- **What (Chris):** a 2 px gap between the arrow and the number of the Git branch tree's ahead/behind counts; a tab property to show the close button when not hovered; and, without it, tabs that don't keep room for the close button until hovered, then animate to reveal it. Asked what the selected and modified tabs do, Chris chose: the selected tab keeps its close button and room, a modified tab its dot's room.
- **Counts:** a tree detail may have a lead before a tab character (`"↗\t13"`), drawn 2 px before the rest (`DETAIL_LEAD_GAP`), its column measured with the gap. The arrow is a glyph, so the gap couldn't be a space of the right width.
- **Tabs:** `TabBar::always_show_close()` shows every closable tab's ×, room always kept (the old room, and the old × on the selected and hovered tab only, are gone). Without it, a tab's close room shows while it's selected, hovered, modified (its dot) or working (its spinner sits before the ×); else the tab ends at its pad. Hovered, the room eases open (the tabs' settle, `TAB_SETTLE`, a frame at a time) and the × comes out from behind the title, fading in; the tabs after it move aside; leaving, it closes. Selecting, or a modified dot coming or going, repaints the bar (its tabs move). `motion::instant()` makes it immediate.
- **Inline bars** (tool windows' tabs) are as wide as their tabs, so as a tab grows the bar is measured again: `DrawCx::set_needs_measure` (new in the kit) marks it from `draw`, laid out at the next frame the animation asks for anyway. Owners reach tab bars with `get_mut_quiet`, so a selection change can't re-measure there; the reveal does it when it draws.
- **No owner uses `always_show_close` yet**: editor and tool window tabs all reveal on hover now. Kitchen sink: an "Always show close" option and a row with it.
- **Verified:** tests (the reveal: no room at rest, the selected tab's and the dot's kept, a hovered tab mid-way then all the way open with the next tab moved, closed again after; selection repainting the bar; the older tab tests on an `always_show_close` bar); kitchen sink snapshots (at rest; settings.toml hovered, revealed); a snapshot of the Git window's counts with the gap.
- **Not verified:** the reveal live; inline bars' re-measure in the workbench beyond the kit's tests.

### D-438 · A small search field's buttons' fills 1 px in

- **What (Chris):** "make the button selection bg size 1px smaller on all sides for the search field in small mode."
- **Done:** in a `.small()` `SearchField`, a toggle's on fill and any button's hover fill are inset 1 px on every side: 20 px squares in the 22 px buttons, in a 26 px field, clear of the focus border by a pixel. The buttons' hit areas and icons are unchanged, and the regular field keeps its 22 px fills.
- **Verified:** a snapshot of the Git log's "Text or hash" with `.*` on and `Cc` hovered (the fill read from the PNG: 20 px tall, a 1 px gap inside the 2 px focus border); the workspace's tests and clippy.

### D-439 · A tab bar scrolled to its end stays there as tabs reveal

- **What (Chris):** with tabs revealing their close buttons on hover (D-437), the last tab of a scrolled bar "is acting like it's still there": hidden again, it left its room as a space at the bar's end. If the bar is at the end of its scroll (within a close button's room of it), keep it anchored to the right so the animation looks right.
- **Done:** whenever the tabs are placed again (`TabBar::place`, each frame of a reveal), a bar scrolled to within a close button's room (`GAP + CLOSE + PAD_RIGHT`, 28 px) of its end is scrolled to its new end. A hovered last tab grows to the left, its × at the right edge, and shrinks back to the edge. Anywhere else the scroll is only clamped, so a bar never shows space past its last tab.
- **Verified:** a test (a 200 px bar scrolled to the end: the tabs' end at the bar's edge every frame of the last tab's reveal and its hiding; it fails with the anchoring turned off); kitchen sink snapshots of the Tabs playground scrolled to the end: at rest, the last tab hovered (the × at the edge), and after (no space); the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, clippy, kit-spike's `--verify-partial`.
- **Not verified:** live.

### D-440 · A working tab reveals its close button too

- **What (Chris):** "if a tab has the spinner it's not doing the resize effect."
- **Why it didn't:** D-437 kept a working tab's close room open, because its spinner was placed from the close button (just before it); without that room the spinner would have run into the title.
- **Done:** the spinner is placed from the end of the title (4 px after it, in the room the tab has had for it since D-404), so it stays still while the close room opens or closes after it. A working tab now keeps no close room unless selected, hovered or modified, and grows on hover as the others do. Revealed, the spinner sits 6 px before the ×.
- **Verified:** a test (a working tab: no close room at rest, its spinner inside it; hovered, grown, the spinner where it was and clear of the ×); kitchen sink snapshots (config.yaml at rest, and hovered with its × after the spinner); the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, clippy, kit-spike's `--verify-partial`.

### D-441 · Tabs' reveals in step: a symmetric curve, edges rounded

- **What (Chris):** "choose an animation curve that will mean that 1 tab shrinking and another expanding are synchronised … a symmetrical curve like ease-in-out."
- **Before:** each tab's close room eased exponentially to its target (the tabs' settle, D-437), and each tab's width was rounded on its own. A tab shrinking and the next growing didn't add up to the same width frame by frame, so every tab after them shook by a pixel.
- **Curve:** a reveal now runs from where it is to its target over a new token, `motion::TAB_REVEAL` (180 ms), on `EASE_TRAVEL` (in-out cubic). The curve is symmetric, f(t) + f(1 − t) = 1, so two reveals that start in the same frame in opposite directions always sum to one. A new target mid-way starts again from where the tab is, over the whole duration. `TAB_REVEAL` is in `motion::CATALOGUE` (the style guide's Motion page).
- **Rounding:** tabs are placed by rounding their edges (cumulative), not their widths: a total that holds still moves nothing after it. Widths can differ from before by a pixel.
- **Verified:** a test (the mouse from one open tab to the next: every frame the two reveals sum to 1 and the tab after both stays put, part way seen); the reveal tests (within a pixel now); the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, clippy, kit-spike's `--verify-partial`.
- **Not verified:** live.

### D-442 · No jumps as the mouse moves across tabs

- **What (Chris):** "It's still possible for other tabs to jump a little … part of the problem is that there's a small gap between the tabs."
- **Why they still jumped:**
  - **The gap:** crossing the 4 px gap between two tabs, the mouse was over no tab for a moment, so one tab started shrinking a few milliseconds before the next started growing. D-441's symmetric curve keeps the sum only for reveals that start together.
  - **Moving on mid-reveal:** a tab the mouse left part way through restarted on its own clock while the next started on another, and their sum drifted.
- **Done:**
  - Each tab's hit area takes half the gap on either side (`tab_at`), so hover goes straight from one tab to the next. A click in the gap now goes to the nearer tab.
  - When any tab's target changes, every tab still on its way restarts from where it is, all with the same start and curve (`step_reveal`). Their sum then moves only by what the targets add or take away. Moving from one tab to another trades one tab's room for another's, so the sum stays put however quickly the mouse goes. Moving off the bar still shrinks it, as it should.
  - The cost: a tab caught mid-way starts its curve again (slow at first, from where it is). It doesn't jump, but it's briefly slower than it was going.
- **Verified:** a test (the gap between two tabs is hovered as one of them; moving from an open tab to the next and on to a third part way: every frame, the tab after them all holds still and the three reveals sum to one; it fails with the shared clock turned off); the other reveal tests; the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, clippy, kit-spike's `--verify-partial`.
- **Not verified:** live.
- **Also fixed:** D-441's entry had replaced this log's "Open Phase 0 items" heading instead of going above it; the heading is back.

### D-443 · Popup windows' corners smooth: a corner mask from the body's radius

- **What (Chris):** "Notice how the popover corners have a strange hard aliased corner, can we fix that?" (a menu and its submenu in windows of their own, D-427).
- **Found:** macOS draws a borderless window's dark outline and shadow from its pixels' alpha cut at a threshold, so round our antialiased corners (6 px on menus, 8 px on popup windows) the outline was whole dark pixels in steps. Our own lighter edge was smooth.
- **Decided:** give the window server the shape as AppKit's own windows do: `-[NSWindow _cornerMask]` (private; Chromium's and Electron's frameless windows answer it too), a stretchable rounded-rectangle image. winit's window class doesn't define it, so ours is added to that class once (`class_addMethod`): the mask for windows given a radius, `NSWindow`'s answer for the rest (the IDE's titled windows). The radius comes from what the window draws: after each paint the host looks for the opaque, unblurred quad filling the window (`host::body_radius`) and sets it when it changes (`platform::set_corner_radius`, then `_cornerMaskChanged` and `invalidateShadow`), so every popup and overlay gets its own radius with no widget changes. No-ops off macOS.
- **Verified:** a test (the body's radius found; a drawn shadow and rows inside left out). Live on a 1x display, the New menu's (6 px) corner over the wallpaper, before and after: the outline's pixels round the curve went from dark (21–22 of 255) in steps to blended (36–47); straight edges unchanged. A 30 pt mask, as a test, rounded the window to 30 pt with a smooth outline, so the window server uses it. Clippy, the workspace's tests and kit-spike's `--verify-partial`.
- **Not verified:** a Retina display (steps there were half the size); Find in Files' 8 px corners looked about the same before and after over a dark window.
- **Revisit:** if a macOS release drops `_cornerMask` (the corners go back to stepped; nothing breaks), or if a popup's body isn't a single quad filling its window (it keeps the old look).

### D-444 · The Terminal's header as RustRover's: + and ⌄ with shells, SSH and Settings

- **What (Chris):** "Let's also improve the controls for the terminal header. Let's make them like this" (RustRover's: the tabs, then + and ⌄; ⌄'s menu lists bash, zsh, New SSH Session…, then Settings with the gear).
- **Header:** the drawn "+" glyph (`PlusButton`) became an `IconBar` of IntelliJ's `generalAdd` and `chevronDown`, with the small hover (D-434), as the Git window's buttons. `IconBar::button_rect` (new) places a menu under a button.
- **⌄'s menu:** the shells installed (`oxide_terminal::shells`: `/etc/shells`' interactive ones (bash, zsh, fish, nu, pwsh, xonsh, elvish; not sh, csh, dash, ksh or tcsh, as IntelliJ offers), then Homebrew's (`/opt/homebrew/bin`, `/usr/local/bin`), then `$SHELL` whatever it is; one per name, the first found; Windows: PowerShell and cmd); New SSH Session…; a divider; Settings. A shell's tab is named after it ("zsh", "zsh (2)"), numbered apart from "Local". A second click on ⌄ closes the menu.
- **New SSH Session…** asks for `user@host` in the status bar's prompt (as New Worktree's, D-428) and runs `ssh` to it on a pty, the tab named after the host; it closes when `ssh` exits, as a shell's does. Nothing more (no saved hosts, keys or options): `ssh`'s own config does that.
- **Settings** opens Settings ▸ Tools ▸ Terminal, a new page with **Shell path** (`terminal.shell`; empty, the default: `$SHELL`, as before). It's the shell "Local" tabs start (+, ⌘T, Open in Terminal). Tools' description now names the terminal; the settings tree's test expects the Tools group, always there now.
- **Verified:** tests (the shells picked from a list: the old ones left out, one per name, uninstalled dropped, the user's own kept; the menu's rows and what each does; tab titles). Snapshots: the header with + and ⌄; ⌄'s menu (bash, zsh, New SSH Session…, divider, Settings with its gear); zsh chosen, a "zsh" tab beside "Local"; Settings opening on Tools ▸ Terminal; New SSH Session… showing its prompt under ⌄. Clippy, the workspace's tests and kit-spike's `--verify-partial`.
- **Not verified:** an SSH session connecting (not run against a host); clicking live (snapshots only); Linux's and Windows' shell lists.

### D-445 · The Problems window as RustRover's: File and Project Errors tabs, a toolbar, a preview (user)

- **What (Chris):** "Let's also improve the problems panel - only file + project errors for now" (RustRover's: File, Security, Project Errors and Qodana as header tabs; the eye, bulb and preview down the left; "No problems in todos.rs" centred). Asked about our filter field (RustRover has none), Chris chose to keep it, small.
- **Tabs:** the File | Project `SegmentedControl` became the header's tabs (the title accessory, an inline small `TabBar` of fixed tabs, as the Git window's, D-428): **File** and **Project Errors**. Project Errors lists errors only, as RustRover's (Project listed warnings too). Security and Qodana left out, as asked.
- **Toolbar** (a vertical `IconBar`, small hover): **View Options** (IntelliJ's `general/show`, new, with the menu mark): Show Errors, Show Warnings (checked when on; turning off the last one shown does nothing) and Group by Severity; they replace the severity menu and the toggle (D-311); fixed (greyed) in Project Errors. **Show Quick Fixes** (`codeInsight/intentionBulb`, new): enabled on a problem; goes there and asks for code actions, as ⌥Enter. **Preview Source** (ours, D-232): off at first, as RustRover's; a split with the selected node's file read-only at its place. Its editor comes from `Workbench::preview_editor`, now shared with the Find window's (it was inline there).
- **The rest:** the filter is a small dark field above the tree (as the Git branches pane's, D-434); the note ("No problems in state.rs", "No errors found in the project", …) is centred in the list; a hairline under the header and beside the toolbar.
- **Verified:** tests (View Options' choices and rows, checked and greyed; Project Errors leaving a warning out). Snapshots on a copy of `axum-service` with an error and a warning added to `state.rs`, after rust-analyzer's results: File (two errors and the warning); Project Errors (the errors only, its tab selected); the View Options menu; a problem selected with the preview on, at its line, coloured; Show Quick Fixes on the warning (the caret moved to 64:14, rust-analyzer's fixes listed); "No file open" centred. Clippy, the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, kit-spike's `--verify-partial`.
- **Not verified:** clicking live (snapshots only); the selected tab is drawn grey as the Git and Terminal windows' tabs are, not RustRover's blue.
- **Found on the way:** a tab bar only reports the tab clicked; its owner selects it (Problems' showed the old tab selected until it did).

### D-446 · Menus' dividers in line with their rows' highlight

- **What (Chris):** "Please also make popover/menu dividers be in line with the hover/selected bg."
- **Done:** `ContextMenu`'s divider was 12 px in from each side, its highlight 6 px (`INSET`); the divider now uses `INSET` too. The Branches popup's divider was `PAD + 4` in from its rows' edges, its selection and hover the whole row; the divider is now the whole row. Those are the only popovers that draw dividers (the rest use `ContextMenu`).
- **Verified:** snapshots: the Terminal's ⌄ menu with Settings hovered (the divider above it starts and ends with the highlight); the Branches popup on a repository (its dividers as wide as the selected row). Clippy, the workspace's tests, kit-spike's and ui-spike's `--verify-partial`.

### D-447 · IntelliJ's Build and Structure stripe icons

- **What (Chris):** "The build panel icon is very small, please resolve, also the structure icon is wrong" (pictures: our stripe, the hammer smaller than its neighbours; IntelliJ's Structure icon).
- **Done:** both were OxIDE's own drawings (D-252's hammer used about half the 20 px box; D-218's was a small tree of three boxes). They're now IntelliJ's expui 20×20 `toolwindows/build` and `toolwindows/structure` (Apache-2.0, credited in `icons/README.md`), drawn edge to edge as the other stripe icons are. The Rust profile's Cargo tree uses the build icon for build scripts too, so it changes there as well.
- **Verified:** a snapshot of the stripes: Structure as IntelliJ's (a line with two boxes), the hammer as large as Debug's bug and Run's triangle. oxide-ui's tests.

### D-448 · The run configurations popup scrolls and searches

- **What (Chris):** "Can we add scroll + search to the run configurations dropdown?"
- **Found:** the popup is a `PopupList` (via `status::Choices`), showing ten rows that only the keys moved through: no wheel or trackpad scrolling and no scrollbar, so on this repository (about 40 configurations) Edit Configurations… was out of reach by mouse.
- **Decided:** in `PopupList`, so every list popup gains it: the wheel and trackpad scroll its rows (a trackpad's px add up to whole rows, a wheel's notch is at least one), the selection left where it is; a 4 px thumb at the right once there are more rows than show (the right-aligned detail moves clear of it). `.searchable(placeholder)` adds a search line as the searchable `ContextMenu`'s (D-426): typing filters by label (any case, matches lit, first selected), ⌫ takes one back, "No matches" when none, the width kept; choices still report the row's index among every item, so owners don't change. `Choices::show_searchable` uses it; the run configurations' lists (the title bar's chooser, Run… and Debug…) are searchable ("Search run configurations"); the destination chooser and the gutter's Run/Debug pair aren't (a few rows).
- **Verified:** a test (the query's rows, their matches and original indices; scrolling stops at both ends). Snapshots on this repository: the chooser with its search line and thumb; scrolled by a trackpad's 200 px; "kit" typed (four rows, matches lit); "zzq" (No matches). Clippy, the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, kit-spike's and ui-spike's `--verify-partial`.
- **Not verified:** a mouse wheel's notches (snapshots send precise scrolls); live.

### D-449 · The run configurations popup: a real search field, a hairline when scrolled, Edit Configurations… pinned

- **What (Chris):** "Please use the proper text input component and have a hairline divider on scroll. Also we could have the edit configurations button be a footer that doesn't scroll. So please have a permanent hairline border above that option too."
- **Search field:** D-448's search line was drawn by `PopupList` itself (its own text, caret and typing). Now the popup is a box (`status::ChoicesBox`, the popup's look) holding a bare `SearchField`, as the Branches popup's (D-317), focused, over the list: typing, the caret, selection, the input method and its clear button are the field's. The field passes ↑↓, Page Up/Down, Enter and Escape up to the box, which works the list (`PopupList::navigate`, `selected_item`); its `on_change` filters the list (`PopupList::filterable`, `set_query`, which replaced `searchable`). `Choices` gives the focus back to what had it when the popup closes (chosen, dismissed or closed).
- **Hairlines:** `PopupList::scroll_hairline()` draws one along its top while it's scrolled (none at the top). `PopupList::footer(n)` pins its last rows below a 9 px gap with a hairline in it: they don't scroll, the filter keeps them, the keys reach them (↑ from the top wraps to them). The run configurations' lists pin Edit Configurations….
- **Verified:** tests (the list's filter keeping the footer, its indices, the footer's place and hit area, ↑ wrapping to it without scrolling; the popup: the field focused, ↑ and Enter choosing the footer, Escape closing, the focus back). Snapshots on this repository: opened (scrolled to the selected configuration: the hairline under the field; Edit Configurations… under its hairline); scrolled by a trackpad; "test" typed and ↓↓ (the third match selected, the field's clear button showing, no hairline at the top); "kit" and Enter (cargo run kit-spike selected in the title bar). Clippy, the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, kit-spike's and ui-spike's `--verify-partial`.
- **Not verified:** live.

### D-450 · The run configurations popup: the kit's bordered search field, a real scroll view

- **What (Chris):** "Again, please use a proper search input, with borders, etc, like from the kitchen sink. And please use a real scrollview so that I can scroll by the pixel, not by the item."
- **Field:** the `SearchField` is now the kit's own (the kitchen sink's): bordered, with the focus border, not D-449's bare one.
- **Scroll view:** the choices are a `PopupList` showing every row, in a `ScrollView` (ten rows high at most, as tall as the rows a search leaves, a "No matches" row's at least), so the wheel and trackpad scroll it by the pixel with the kit's overlay scrollbar and momentum. A `PopupList` that shows every row now lets scroll events through (it took them, D-448). It opens with the selected configuration as the last row in view. The scroll view's top hairline (D-433) marks it scrolled; the shell's colour barely shows on a popup (38,40,43 on 43,45,48, measured), so `ScrollView::set_top_hairline_color` (new) gives it the border's here, as the footer's line.
- **Footer:** Edit Configurations… is a one-row `PopupList` of its own under a permanent hairline, outside the scroll view (D-449's `PopupList::footer` and `scroll_hairline` are gone). The box (`ChoicesBox`) moves the selection through the list and on to the footer and back (`status::step`; `PopupList::select_none`, `selected_row`), revealing the list's row in the scroll view (`EventCx::reveal_rect_in`, new: the reveal walks up from the list, not the box). With nothing matching, the footer's row is selected, so Enter edits. A list's rows outside the damage aren't drawn (`Scene::shows`), now that a long one is drawn whole.
- **Verified:** tests (the list from no selection; ↑↓ stepping through a list and its footer and round, a list alone wrapping; the popup's field focused, ↑ and Enter choosing the footer, Escape closing, the focus back). Snapshots on this repository: opened (the bordered field focused, the current configuration last in view, the footer under its hairline); a trackpad's 37 px (rows cut part-way at both edges: by the pixel; the hairline under the field); "test" and ↓↓; "kit" and ↑ (the footer selected); a query matching nothing (the list down to "No matches", the footer selected) with `OXIDE_VERIFY_LAYOUT=1` (no mismatch as the scroll view's height changed). Clippy, the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, kit-spike's and ui-spike's `--verify-partial`.
- **Not verified:** live (snapshots don't show the overlay scrollbar, which shows while scrolling).

### D-451 · Tool windows' selected tab blue while the window has the focus; the Terminal's grey (user)

- **What (Chris):** after D-445 noted Problems' selected tab drawn grey where RustRover's is blue, Chris chose: blue while that tool window has the focus, grey otherwise; the Terminal's stays grey (D-146, RustRover's Terminal).
- **Done:** the workbench records the tab bars in each tool window's header as it builds them (`tool_tab_bars`), and when the focus moves (only then, D-367) sets each one focused if the focus is in its window (`TabBar::set_focused`, as editor groups', D-131). `TabBar::stays_grey()` (new) ignores the focus; the Terminal's uses it. Problems, Git, Run, Build, Debug and Find's tabs turn blue.
- **Verified:** a test (a grey bar ignores the focus). Snapshots on a copy of `axum-service`: Problems opened (File blue); the Project tree clicked (File grey); the Terminal with its session focused (Local grey). Clippy, the workspace's tests, kit-spike's and ui-spike's `--verify-partial`.

### D-452 · The Run window's empty state as RustRover's; both link to OxIDE's documentation (user)

- **What (Chris):** "For 2 - let's align with RustRover" (the tool-window pass, whose one sure difference was Run's empty state). **Supersedes** D-239's "Nothing to show" for Run.
- **Done:** Run's empty state is Debug's, worded for running: "To run your code, do one of the following:", the gutter's Run icon, "Run" in the editor's context menu, "Launch a run configuration (⌃⌥R)" (the link opens the Run… chooser), and "Running code". `debug::empty_state` takes the wording (`StartHints`); `EmptyLink::ChooseDebug` became `Choose`. Both help links now open OxIDE's own documentation (`run-configurations`, `debugger`) instead of RustRover's guide (D-239 linked it until OxIDE had documentation, D-431).
- **Verified:** a snapshot of the Run window empty; the workspace's tests.
- **Not changed:** Build, Debug, Commit, Structure and Notifications showed no difference that's sure without RustRover's own (Structure's sort and filter toolbar, where Notifications puts its note).

### D-453 · Terminal settings as RustRover's page (user)

- **What (Chris):** "For Terminal settings, we are pretty light, let's try to add some more options" (RustRover's Tools ▸ Terminal page).
- **Done** (each works; defaults keep the terminal as it was, but the bell, which RustRover rings, and middle-click paste):
  - **Project Settings** (per project): Start directory (relative to the project; empty or missing: its folder), Environment variables (`NAME=value;…`, IntelliJ's field; `terminal::parse_env`).
  - **Font Settings:** Font (tried before the usual chain), Size, Line height (1.0 to 1.5; the text centred in taller rows on whole device pixels).
  - **Application Settings:** Shell path (D-444), Default tab name, the program's title as the tab's name (never, while a command runs (default), always; `Session::title` from OSC 0/2, cleared on reset), minimum contrast ratio (off, 3, 4.5 (default), 7: `oxide_terminal::with_contrast`, WCAG's luminance, the least mix towards white or black that reaches it), Audible bell (BEL: `NSBeep`, `oxide_ui::beep`, new), Close session when it ends (off: "[Process completed with exit code N]", the tab kept), Mouse reporting, Move focus to the editor with Escape, Copy to clipboard on selection, Paste on middle mouse button click, Highlight hyperlinks (off: no links), Use Option as Meta key (off by default, unlike Chris's RustRover: on, ⌥3 would stop typing # on a UK layout), Cursor shape (alacritty's default cursor style, so programs' own still win).
  - Applied to open sessions when settings change (`TerminalView::set_options`; measured and fitted again).
- **Left out:** the engine choice, command completion, separators between commands and shell integration (OxIDE has none of these yet); override IDE shortcuts; Column width (the glyphs sit on the font's own cell grid); Configure colors… (themes hold the terminal's colours, D-339); Fallback font (the chain after the chosen one); virtualenv and `node_modules/.bin` on `PATH` (a language's tools: those would be profile contributions to the terminal's environment, D-070).
- **Verified:** tests (the settings' defaults are `TerminalSettings::default()`; environment parsing; contrast lightened just enough, white untouched, darkened on light). Snapshots: the page in its three sections; with a settings file in a scratch state folder: size 18, line height 1.4, tab name "Shell" and `OXIDE_PROBE=works` (`echo $OXIDE_PROBE` printed `works`); with Close session off, `exit 3` left the tab saying "[Process completed with exit code 3]". Clippy, the workspace's tests with `OXIDE_VERIFY_LAYOUT=panic`, kit-spike's and ui-spike's `--verify-partial`.
- **Not verified:** the bell, ⌥ as Meta, middle-click paste, copy on selection and Escape live (they need real keys and mouse); the cursor's shape (the snapshot caught the blink's off phase); fonts other than the default.
- **Also:** the Settings tree's search test expects the Terminal page for "edit font" now (its font, and "editor" in Escape's setting).

### D-454 · Sounds for an agent's plan and its questions (user)

- **What (Chris):** "Can you also add alert sound options for plan and ask questions skills to alert that interaction is required?"
- **Found:** both already rang D-377's "AI agent needs input", with permission requests: one sound for three kinds of waiting.
- **Done:** two events of their own on the Sounds page: **AI agent's plan is ready for review** (a permission request carrying a plan, leaving plan mode, D-323) and **AI agent asks a question** (an elicitation, D-322). The old event is now **AI agent asks for permission**, its key kept (`sounds.agent_needs_input`), so a sound chosen before stays. The new ones default to **Same as permission requests** (`SAME_AS_PERMISSION`, offered first in their menus), so whoever chose a sound for "needs input" still hears it for plans and questions until they choose another or None; choosing it in Settings previews the permission sound.
- **Verified:** tests (every event silent by default; plans and questions play the permission sound until set, then their own or none). The workspace's tests, clippy.
- **Not verified:** live with an agent (it'd take a real plan and a real question from one).

### D-455 · `phase-1` merged into `main`; work continues on `phase-4` (user)

Chris: "Why don't we merge phase-1 onto main - we've used this branch far too long. Then we can start a phase-4 branch and get started on C#."

- **The merge:** `main` was an ancestor of `phase-1` (394 commits behind, none of its own), so it was fast-forwarded to `phase-1`'s end (`47c2b7c`, D-454). There's no merge commit, and `main` was moved without being checked out, so the shared working tree and other sessions' uncommitted changes were left as they were.
- **The new branch:** `phase-4`, named for PLAN.md §4's Phase 4 ("breadth"), where the remaining languages (C# first) belong. Work since D-410 (Go, Lua, Terraform, Nix) was already breadth work done on `phase-1`.
- `phase-0` and `phase-1` are kept as they ended. Nothing was pushed: `origin/main` and `origin/phase-1` are where they were.
- CLAUDE.md's Git rule now names `phase-4`.
- **Revisit:** at the next phase change, or if Phase 2/3 platform work needs a branch of its own.

### D-456 · C#, milestone 1: the language, and Roslyn's language server (user)

The first of four milestones, after Go's (D-410): the language; then running and tests; debugging (netcoredbg); a .NET profile (solution, projects, NuGet). Chris chose Roslyn's server over csharp-ls, and allowed installing it and netcoredbg to verify.

- **`oxide-lang-csharp`:** tree-sitter-c-sharp 0.24 (MIT, depends only on `tree-sitter-language`), for `.cs` and `.csx`.
- **Highlighting:** upstream's query, curated. Upstream starts with `(identifier) @variable`, which would win everywhere under OxIDE's first-match rule, so the order was rebuilt in Rider's Darcula colours:
  - declarations and calls of methods as functions;
  - types where a type goes, type parameters, properties (and PascalCase member accesses), fields, enum members as constants;
  - attributes as annotations, `///` as doc comments;
  - built-in types, `var`, `nameof` and `value` as keywords;
  - `{ }` in interpolated strings in the keyword colour;
  - preprocessor lines, and .NET 10's file-based app directives (`#:package`).

  Roslyn's semantic tokens layer over it.
- **Structure:** types and members are symbols and sticky headers. A file-scoped namespace isn't a symbol: its types are its siblings in the tree, and Rider's structure starts at the types. `using`s fold together.
- **Roslyn's server** (`roslyn-language-server`, Microsoft, MIT; the server VS Code's C# extension runs):
  - **Installed** as a .NET tool from Microsoft's public `vs-impl` feed (it isn't on nuget.org), the install command given as the hint. VS Code's copy (`ms-dotnettools.csharp-*/.roslyn`) is used if the tool isn't there.
  - **Started through `dotnet`** with its assembly, `--stdio` and a log folder in the temporary folder (`launch_for`). Its app host looks for .NET only in the default places, so it fails with Homebrew's ("You must install .NET", unless `DOTNET_ROOT` is set); `dotnet` finds its own runtime. It targets .NET 10 with `rollForward: Major`, so it runs on the 11 SDK here.
  - **Told what to load:** it loads nothing until it's told, so it's sent `solution/open` with the root's solution (`.slnx` or `.sln`), else `project/open` with the projects up to four folders down (skipping `bin`, `obj` and dot-folders).
  - **Rooted** at the nearest solution's folder, else project's, else the repository.
- **Platform: `LanguageServer::on_start`:** notifications a server is sent once it's initialized, for its root (`OnStart`, `language::send_on_start`), sent after `initialized` and the settings by `LspClient::send_notification`, on start and on restart. Every constructor names it; plugins' servers have none.
- **Verified:**
  - tests: query and grammar, symbols, highlights on a sample, roots and what the server is sent;
  - headless snapshots of a temp solution (`dotnet new sln` + `console`, an `.slnx`): Roslyn's diagnostics (a string assigned to an `int`, an incomplete member access: "3 problems"), its semantic colours, completion after `order.` (`Add`, `Count`, `Name`, `Equals`…), and breadcrumbs `Program › Main()`.
- **Not done yet:**
  - restoring when Roslyn asks (`workspace/_roslyn_projectNeedsRestore` is answered with nothing; the sample was restored by `dotnet new`);
  - Razor (`.razor`, `.cshtml`);
  - `.csproj`/`.sln` icons and their model (the profile, milestone 4).

### D-457 · C#, milestone 2: running and tests

The second of D-456's milestones.

- **Runnables** (`runnables.rs`, from the parsed tree), as Rider's gutter:
  - **Entry points:** `static Main`, and a file's top-level statements (the ▶ on the first).
  - **Tests:** methods with xUnit's, NUnit's or MSTest's test attributes (`Fact`, `Theory`, `Test`, `TestCase`, `TestCaseSource`, `TestMethod`, `DataTestMethod`, qualified or with `Attribute`), and each class that has them.
  - **Paths:** a test's path is its class's full name, as the test tools name it (namespace, with nested classes joined by `+`), then the method.
- **The .NET configuration type** (`run.rs`, id `dotnet`): a `dotnet` command line and a working directory, as Go's (D-412).
  - **From the gutter**, each run in the file's project folder:
    - `dotnet run` for an entry point, or `dotnet run file.cs` for a .NET 10 file-based app outside any project (scripts with `#!/usr/bin/env dotnet` open as C#);
    - `dotnet test --filter FullyQualifiedName=Ns.Class.Method` for a test, or `FullyQualifiedName~Ns.Class.` for a class.
- **Test results:** a `dotnet test` gets `--logger console;verbosity=normal` (unless it names a console logger).
  - **Parsing:** its `Passed`/`Failed`/`Skipped <name> [time]` lines become events. A failure's `Error Message:` and `Stack Trace:` come after its line, so the failure is given when the next result or the summary arrives.
  - **Nesting:** names nest as Rider's tree: `Ns.Class::Method`, and a theory's cases under their method (`…::Positive::Positive(n: 2)`).
  - **Rerunning chosen tests** swaps in a `--filter` of their names (a theory's cases run with their method).
  - **Why the console logger:** it needs nothing installed and prints results as they finish. TRX would need a file read when the run ends.
- **Detection** reads the `.csproj`s (no tool runs):
  - `dotnet run <Project>` for each `OutputType` `Exe`/`WinExe` project;
  - `dotnet test` for the solution if there's one, else one per test project (`IsTestProject`, or a reference to xUnit, NUnit, MSTest or the test SDK).
- **Verified:**
  - tests: names and filters, durations, the console format as the .NET 11 SDK prints it with xUnit v3 (captured from a real run), the logger added, a rerun's filter, runnables (nested classes, file-scoped namespaces, top-level statements), commands for runnables, detection;
  - headless snapshots of a temp solution (console app + xUnit project, `dotnet new`, packages restored from nuget.org):
    - running the test class from its line gives the tree (skipped, passed, a theory's two cases, a failure: "Tests failed: 1, passed: 3 of 5 tests") with results in the gutter;
    - running `Main` printed its line and exited 0;
    - `dotnet run tool.cs` ran a file-based app.
- **Not verified:** NUnit's and MSTest's output (VSTest's console logger is the same for every adapter, but not run here); Microsoft.Testing.Platform's `dotnet test` (opted into by `global.json`), whose output differs.

### D-458 · C#, milestone 3: debugging with netcoredbg; attaching to a waiting program

The third of D-456's milestones.

- **The adapter:** netcoredbg (Samsung, MIT; Microsoft's vsdbg may only be used in Microsoft's products), `--interpreter=vscode` over standard input and output, `adapterID` `coreclr`, `justMyCode`.
  - **Where it's found:** on PATH, else where its release is unpacked (`~/.local/share/netcoredbg`, `~/.netcoredbg`).
  - **Installed here:** 3.2.0 (June 2026), the first release with an official `osx-arm64` build.
- **Debugging a program** (`dotnet run …`):
  - **Build:** `dotnet build` with the run's project, configuration, framework and runtime (or a file-based app's `.cs`), plus `-getProperty:TargetPath`, which builds and prints only where the assembly went.
  - **Launch:** netcoredbg launches that `.dll` with the arguments after `--`. A multi-targeted project gives no single path; it's asked to choose one with `-f`.
- **Debugging tests** (`dotnet test …`): the tests run in VSTest's host, a child of `dotnet test`, so there's nothing to launch.
  - **The host waits:** `VSTEST_HOST_DEBUG=1` makes it print `Process Id: N, Name: dotnet` and wait for a debugger.
  - **netcoredbg attaches:** OxIDE attaches to that process. xUnit notes "an attached debugger", and the breakpoints bind as the test assembly loads.
- **Platform (no language named):**
  - **`DebugPlan::waits`** (`WaitsFor`): the build is a program that waits for a debugger.
    - It isn't waited for; each line of its output is offered to `waits`, and the first it takes gives `launch` its text.
    - It runs on, its output in the Debug console.
    - It's started in its own process group, and the group is killed when the session stops, fails to launch, or is dropped. Killing `dotnet test` alone left VSTest's runner and the frozen host behind; I saw both still running after a session ended before the fix.
  - **`"request": "attach"`** in a plan's `launch` arguments is sent as DAP's `attach` (VS Code's launch configurations say it the same way).
  - **A configuration's environment variables are now added to a plan's build's own.** `debug_plan` used to replace them, which dropped `VSTEST_HOST_DEBUG`. No plan had its own before.
- **Inline values found the wrong line:** a frame named `Shop.Program.Main()` was shortened only at `::`, so the function's line wasn't found and the search started 200 lines up: `order`'s value showed after a `/// An order.` comment. Now the name is also cut at `(` and at its last `.` (Go's `main.greet` too), with a test.
- **Bug of my own, found live:** the first version of the waiting reader took `launch` on the first line of output (a tuple pattern evaluated `take()` whether or not the line was ready), so attaching never happened. Fixed with `let` chains, and found by tracing.
- **Verified:**
  - tests: the plans (build options, the assembly from the build's output, the host's environment, the process line, the attach arguments, a command that can't be debugged), inline values for a dotted name;
  - headless snapshots on a temp solution:
    - **`Main`:** a breakpoint in `Main` stopped, with the frames, `order = {Shop.Order}`, and the inline value on the right line;
    - **a test:** debugging `Adds` from its line stopped at its breakpoint inside xUnit's invoker, with `this` and `o`;
    - **cleanup:** after the snapshot ended mid-session, no `testhost`, `vstest.console` or netcoredbg was left;
  - a hand-driven DAP script against netcoredbg's attach, before wiring it.
- **Not verified:** NUnit's and MSTest's hosts (same VSTest host); Microsoft.Testing.Platform test projects (they're executables: those would debug as programs); Windows' `taskkill` path.

### D-459 · C#, milestone 4: the .NET profile (solutions, projects, NuGet packages)

The last of D-456's milestones. `oxide-profile-dotnet` is active for a `.sln`, `.slnx` or `.csproj` in the folder. A file's project is its nearest solution's folder, else its project's (`oxide_lang_csharp::dotnet_root`, the folder Roslyn's server loads). Opening a solution opens its folder through that lookup, with no `opens_as` needed.

- **Sync** (a `BackgroundTask`, as Cargo's and Go's):
  - **What it runs:** `dotnet --version`; then `dotnet sln <file> list` for a solution, else the `.csproj` files up to four folders down; then `dotnet msbuild <project> -getProperty:TargetFramework,TargetFrameworks,OutputType,IsTestProject,AssemblyName -getItem:PackageReference,PackageVersion,ProjectReference` for each project.
  - **Why MSBuild's evaluation:** reading `.csproj` files would miss `Directory.Build.props`, imported targets and central package management. Versions come from the reference, else its `VersionOverride`, else `Directory.Packages.props`' `PackageVersion`. Nothing is built or restored, and evaluating a project took about 130 ms here (the build server is reused).
  - **Project kinds:** a project is `tests` (`IsTestProject`, even though test projects are `Exe`s), `program` (`Exe`/`WinExe`) or `library`.
  - **When it runs:** on start, on demand, and when a project file, the solution or a shared `.props`/`.targets` changes from what it last read. Files under `obj`/`bin` (NuGet's generated props) don't count. Settings ▸ Languages & Frameworks ▸ C# ▸ .NET can turn the automatic sync off.
  - **Its steps** go to the Build window's Sync tab. `DOTNET_NOLOGO` keeps the first-run banner out.
- **The .NET tool window** (right, the Cargo window's tree and filter): each project (`program · net11.0`, `tests · net11.0`, `library · net8.0;net10.0`), its packages with versions, and the projects it references. Enter opens a project's `.csproj`, or a referenced one's.
- **Restore NuGet Packages** (`dotnet restore`, then a sync). File changes don't start a second sync while a restore runs.
- `bin` and `obj` are excluded. Solutions and project files (`.csproj`, `.props`, `.targets`) get our own icons. The XML language now takes `.slnx` and `.nuspec`.
- **User documentation:** `docs/profile-dotnet.md` covers the language and the profile together, as Go's page does: activation, the window, the sync, restore, highlighting, Roslyn's server (how to install it), the gutter, the run type, tests and debugging (where to put netcoredbg).
- **Verified:**
  - tests: MSBuild's JSON (central versions, overrides, multi-targeting, Windows-style references), `dotnet sln list`, detection and roots, which changes count, the window's rows, filter, note and Enter;
  - a headless snapshot of the temp solution: the profile picked ("Automatic (.NET)"), the tree (App.Tests with 4 packages and its reference to App; App as a program), and the sync's steps (334 ms in all).
- **Not done:** adding and updating packages (Rider's NuGet window: searching nuget.org needs the network), F# and VB projects in the tree (they'd evaluate the same way; their languages aren't in OxIDE), solution folders, and restoring when Roslyn's server asks (`workspace/_roslyn_projectNeedsRestore`, D-456).

### D-460 · TypeScript, JSX and TSX files get icons of their own; New ▸ JSX File and TSX File (user)

- **What (Chris):** "The icon for Typescript file is javascript lol - please fix that. Please also add a JSX and TSX file option."
- **Why it happened:** the TypeScript language contributed no file icons, so every one of its extensions fell back to the platform's generic mapping (`icons::for_file`), which gives `.ts`, `.tsx` and `.jsx` the JavaScript icon. The New menu (D-426) shows a kind with its language's icon for its extension, so **TypeScript File** had JavaScript's there too.
- **Icons:** IntelliJ Community has no TypeScript or JSX icons (WebStorm's JavaScript plugin isn't open source), so they're our own, in the shape of the JavaScript file icon (`javaScript.svg`'s rounded square):
  - **TS:** TypeScript's blue, with "TS" drawn as strokes;
  - **JSX:** a generic three-orbit atom on JavaScript's yellow;
  - **TSX:** the same atom on TypeScript's blue.

  Contributed for `.ts`/`.mts`/`.cts`, `.tsx` and `.jsx`; plain JavaScript keeps the platform's icon. The platform's mapping is unchanged, as the fallback without the language.
- **New menu:** **JSX File** (`.jsx`) and **TSX File** (`.tsx`), after JavaScript File and TypeScript File.
- **Docs:** the TypeScript profile's page says which icon each kind of file gets and what the + menu makes (it said "the generic script icon").
- **Verified:** headless snapshots of a temp folder: the Project view's four files, each with its icon, and the + menu filtered by "sx" listing JSX File and TSX File with theirs; the three icons rendered at 16× beside JavaScript's. The workspace's tests, clippy.

### D-461 · Java's analysis: IntelliJ Community's platform, headless, behind LSP; the spike (user)

**Chris's choices** (the JVM plan, "Let's get at it"):
- **Java:** asked what IntelliJ Community uses ("that's FOSS, right, so we should be able to use that?"), he chose to **build a wrapper now**. That's OxIDE's own IntelliJ plugin serving IntelliJ Community's Java analysis over LSP, chosen over Eclipse JDT LS and over JetBrains' proprietary "Java and Kotlin by IntelliJ IDEA".
- **Kotlin:** JetBrains' kotlin-lsp.
- **Gradle's model:** a Gradle init script printing JSON.
- **Scope:** everything, as Go's and C#'s.
- **Recorded in ADR 0019.**

**The spike (`spikes/intellij-lsp-spike`, README with the numbers):**
- **The platform:** IntelliJ Community 2026.3.0.1's published build (`ideaIC`, 662 MB; `productCode: IC`; 66 Community plugins: Java, Gradle, Maven, Kotlin…). It's still published, though the last standalone Community download is 2025.3.
  - Its licence file is the "JetBrains Open-Source Build Terms" 1.3: Apache-2.0 code, plus data-collection and update terms.
  - It needs Java 25+ and bundles no runtime. It ran on Homebrew's OpenJDK 27.
- **Starting it:** a launcher from `product-info.json` (`idea.sh` is the Linux launcher), headless, with its own config and system folders.
- **The plugin** (Kotlin, built with `kotlinc` against the platform's jars, no Gradle plugin) adds the `oxide-lsp` command, served over stdio with the bundled lsp4j.
- **All five checks** worked on a plain folder, a Gradle 9.9 project (Guava, JUnit 5, Java 17 toolchain) and a Maven one, both through a driver and **from OxIDE** (a spike-only plugin, `OXIDE_PLUGIN_PATH`):
  - **import:** IntelliJ's own Gradle and Maven importers; it picked JDK 17 for the toolchain by itself;
  - **edits;**
  - **diagnostics:** with IntelliJ's inspections;
  - **completion:** in IntelliJ's ranking;
  - **definition and hover:** a JDK source opens from a read-only copy.
- **Measured, with a 1 GB heap:**
  - first diagnostics 2.5 s (plain folder), 3.4 s (Maven, its sync 2.7 s) and 6.1 s (Gradle, its sync 4.5 s); 7.1 s with the JDK indexed from cold;
  - diagnostics after an edit 340 ms; completion 360–600 ms first, then 23–70 ms; definition about 10 ms; hover 40–70 ms;
  - 1.24–1.45 GB resident (2.8 GB with the platform's own 2 GB heap).
- **Eclipse JDT LS on the same projects:** 2.3 s (Maven) and 7.6 s (Gradle) to first diagnostics, completion 10–80 ms, about 1 GB resident, 51 MB on disk. Its messages are weaker, it has no inspections, and it writes `.project`, `.classpath` and `.settings` into the project.
- **The plan's exit is met** (under 20 s, under 1.5 GB): **go ahead**.

**Problems found and fixed in the spike** (the product keeps the fixes):
- **A 63 s stall:** a plain read action blocked writes the passes needed. Fixed with requests in order on one queue, and analysis in read actions that give way to writes and retry in smart mode.
- **The JDK vanished:** it was added only in memory, and IntelliJ reloaded its SDK table from disk. Fixed by saving it at once.
- **The server saved the client's unsaved text to disk on exit.** Fixed: autosave off, unsaved documents discarded.
- **`.idea` in the user's folder.** Fixed: IntelliJ's project lives in the server's system folder, and the user's Gradle or Maven build is linked into it.
- **Gradle's and Maven's syncs** report through different events; both are waited for, and a reopen gets a short grace period.
- **Completion:** IntelliJ's ranking kept through `sortText`; postfix templates left out until they're sent as edits.
- **My own bugs:** a never-ending wait on reopening (no sync comes); and the spike's folder broke the workspace build for a moment by having no `Cargo.toml` (fixed at once).

**Still to handle in the product** (milestone 2):
- one system folder per server (the platform's single-instance lock);
- turning off Gradle's daily compatibility fetch from `download.jetbrains.com`;
- completion waiting for smart mode;
- hover as Markdown (not stripped HTML);
- trimming unused plugins from the unpacked platform (2.2 GB).

**What was installed** (with Chris's OK), all under `~/.cache/oxide-spike`, outside the repository: IntelliJ Community's build and JDT LS.

### D-462 · JVM, milestone 1: Java, Kotlin and Groovy; the machine's JDKs

The second of ADR 0019's milestones (D-461 was the spike).

**`oxide-lang-java`** (tree-sitter-java 0.23, MIT)
- **Highlighting:** upstream's query, curated (its leading `(identifier) @variable` would win everywhere), in IntelliJ's Darcula colours for Java:
  - keywords, including primitive types, `this`, `true`, `null` and `var`;
  - method and constructor declarations;
  - annotations, fields (declared, or read through `this.`), and constants and enum constants in italic purple;
  - type parameters, and Javadoc (rendered in place).

  As in IntelliJ, class names and method calls stay plain.
- **Structure:** types, methods, constructors, fields and enum constants, but not locals; IntelliJ Community's icons (`expui`, Apache-2.0, taken from the 2026.3 build's icon jar). Imports fold.
- **Runnables:**
  - `main`, by Java 25's rules (JEP 512): `void`, not private, no parameters or a `String[]`, static or instance, in a class or a compact source file;
  - JUnit 4 and 5 and TestNG tests (`@Test`, `@ParameterizedTest`, `@RepeatedTest`, `@TestFactory`, `@TestTemplate`) and their classes, named by binary name (`shop.CartTest$Empty`, as JUnit and Gradle report them).

  They run once the build tools' run configurations exist (milestones 3 and 4).
- **JDKs** (`jdks.rs`, files only):
  - **Where it looks:** macOS's `JavaVirtualMachines` (the system's, and the user's where IntelliJ downloads), `~/.jdks`, Homebrew's `openjdk*`, SDKMAN's, Gradle's `~/.gradle/jdks`, mise's and asdf's, `/usr/lib/jvm`, Windows' usual folders, and `JAVA_HOME`.
  - **Reading:** each JDK is read from its `release` file, kept once, newest first.
  - **The setting:** **Settings ▸ Languages & Frameworks ▸ Java ▸ JDK**, per project. Automatic takes the version the project asks for (`.java-version`, `.sdkmanrc` or `.tool-versions`; `temurin64-17.0.2` is 17), else the newest JDK found. `oxide_lang_java::jdk(settings, root)` is for the server and the run types.
  - **On this Mac** it finds Homebrew's OpenJDK 27 and `openjdk@27`, and Zulu 17.

**`oxide-lang-kotlin`** (tree-sitter-kotlin-ng 1.1, MIT; fwcd's tree-sitter-kotlin links its own tree-sitter)
- **Coverage:** `.kt`, `.kts`, and Gradle's Kotlin build scripts by name, with IntelliJ's Kotlin, Kotlin script and Gradle Kotlin script icons.
- **Highlighting:** our own query, since the crate ships none:
  - **Keywords:** the grammar reads `true`, `false` and `null` as identifiers, so they're matched by text.
  - **Declarations:** function declarations, annotations and type parameters.
  - **Properties:** declared ones, `val`/`var` constructor parameters, and ones read through `.`, but not calls through `.`.
  - **Constants** in italic purple, and KDoc.
  - **Templates:** `${…}` in the keyword colour. A simple `$x` is the string's own text to this grammar, so it stays green, unlike IntelliJ.
- **Structure:** classes, objects, companions, functions and properties, not locals.
- **Runnables:** a top-level `main`, an object's or companion's `@JvmStatic main`, and `@Test` functions and their classes.

**`oxide-lang-groovy`** (tree-sitter-groovy 0.1, MIT: Java's grammar with closures, `def`, command calls and Groovy's strings)
- **Coverage:** `.groovy`, `.gradle` (with the Gradle icon), `.gvy`/`.gy`, and Jenkinsfiles by name and `#!` line.
- **Highlighting:** our own query after Java's, with single-quoted strings as strings and map keys as properties.
- **Structure:** classes, methods and fields, and a script's top-level blocks (`plugins`, `dependencies`; a `tasks.register('hello')` is labelled by its name, `register`); blocks nested in them aren't symbols.

**Verified:**
- tests: queries load; highlights on samples; structure (members, not locals); runnables (nested classes, a private `main` that isn't one, a Java 25 compact file, a companion's `main`); JDK discovery on fake JDK folders (a macOS bundle, Homebrew's layout, one listed twice) with `.java-version`, `.sdkmanrc` and `.tool-versions`;
- headless snapshots of a Java file, a Kotlin file and a `build.gradle.kts` in a temp copy of the Gradle sample.

**Not done:** servers (milestone 2), so no semantic colours yet; run configurations (milestones 3 to 5).

### D-463 · JVM, milestone 2: Java's and Kotlin's servers; servers OxIDE downloads; LSP's `initialize` waited for (user)

Chris's choices: the plugin ships as a **prebuilt jar in the repository** (over building it in OxIDE's build or on first use), and **install kotlin-lsp** to verify Kotlin.

**Servers OxIDE downloads (platform; no language named)**
- **`LanguageServer::download`:** what it is, a versioned cache folder, one archive per OS and architecture (URL, SHA-256, size), and parts to prune. Also `LanguageServer::env`, environment variables the server starts with.
- **Consent:** the first time a file the server handles opens, the consent dialog asks "Download …?", with its size and host. The answer is remembered per version (`consent.json`, `download:<folder>`).
- **The fetch** (`downloads.rs`, on a worker):
  - **Download:** `curl`, which macOS, Linux and Windows 10+ ship. Rust's HTTP clients would need a C TLS library (`ring` or `aws-lc-rs`), which CLAUDE.md asks a decision for.
  - **Check:** SHA-256 (`sha2`).
  - **Unpack:** `zip`, or `flate2` with `tar`; Unix permissions are kept, a lone top folder is flattened, and the listed parts are pruned.
  - **Finish:** moved into the data folder's `downloads/` and marked `.complete`.

  Notifications say when it starts and if it fails. Analysis starts the server on the wake after it's ready.
- **Tested:** the whole path through `curl` with a `file://` archive (placed, pruned, marked; a wrong checksum leaves nothing behind); the dialog in a snapshot with a fresh state folder.

**LSP's `initialize` is now waited for (platform bug, found by kotlin-lsp)**
- **The bug:** `LspClient` sent `initialized`, `workspace/didChangeConfiguration` and the first `didOpen` straight after the `initialize` request, without waiting for its answer, which LSP forbids. kotlin-lsp drops notifications that come early ("Notification handler for initialized is not found"), so it never imported the project and answered nothing in OxIDE, though it worked from a driver that waits.
- **The fix:** the writer sends `initialize` and any replies to the server's requests at once (so a `window/showMessageRequest` during initialization can't deadlock). It holds every other message until the answer arrives, then sends them in order. It only polls while holding messages, and blocks otherwise, so idle stays idle.
- **Checked:** gopls on the Go sample was unchanged (its diagnostic and inlay hints).

**Java's server** (`oxide-lang-java/src/server.rs`; `servers/intellij-lsp`)
- **The plugin** moved from the spike to `servers/intellij-lsp/` (Kotlin; `build.sh` pins the platform, IC-263.7307.353, and checks it). Its 36 KB jar is committed in `dist/`, with `SOURCES.sha256`; a test fails if the sources changed since the jar was built.
- **Since the spike:**
  - every JDK OxIDE found is registered (`oxide.jdks`), and the project's set (`oxide.jdk`). Without that, a fresh state's Gradle import found no JDK 17 for its toolchain and nothing resolved;
  - hover is Markdown (the declaration as a Java code block, then the Javadoc);
  - completion waits for indexing to settle.
- **The platform:** IntelliJ Community 2026.3.0.1's published build (`ideaIC`, one 662 MB archive for every OS, SHA-256 from our own download, since the repository publishes none), downloaded with consent. 31 plugins a headless Java server never loads are pruned: the IDE goes from 2.2 GB to 1.6 GB. That was checked on the plain, Gradle and Maven samples; the Kotlin plugin stays, as Gradle's support may need it.
- **Started from Rust** (no Python): this OS's launch entry in `product-info.json` (class path, VM options, its JVM arguments with `$APP_PACKAGE` filled in), then ours (later wins):
  - a 1 GB heap, a 240 MB code cache and the serial collector;
  - headless, projects trusted;
  - Gradle's daily compatibility fetch pointed at nothing (`gradle.compatibility.config.url`, a registry key, found in the Gradle plugin);
  - the JDKs.

  It runs on a JDK 25+ OxIDE found: the project's if it is one, else the newest. Each project gets its own config and system folders (the platform allows one process per folder) and `idea.properties` with statistics and update checks off. The plugin is written to a shared plugins folder when it differs.
- **Its root:** the nearest Gradle settings' folder, else the outermost of a run of `pom.xml` folders, else the nearest Gradle build, else the repository.
- **Settings:** the JDK setting reaches the launcher through `ServerConfig`.
- **Verified from OxIDE**, on a temp copy of the Gradle sample with the cache linked to the pruned platform:
  - JDK 27 and Zulu 17 registered; Gradle imported on Zulu 17;
  - "2 problems" with the type error;
  - completion after `names.` (`iterator`, `contains`… with their signatures);
  - Quick Documentation for `ImmutableList`: its declaration coloured, and Guava's Javadoc.

**Kotlin's server** (`oxide-lang-kotlin/src/server.rs`)
- **What it is:** JetBrains' kotlin-lsp 271.2085.0 (now "IntelliJ Language Server by JetBrains"; IntelliJ's platform with its own runtime, 1.1 GB unpacked). Six archives (macOS, Linux and Windows on both architectures), with JetBrains' published SHA-256s, downloaded with consent.
- **Started** with `--stdio`, a system folder per project, and `--data-sharing=none`, plus a 1 GB heap through `IJ_JAVA_OPTIONS` (without it, 4.1 GB resident). Rooted as Java's.
- **Verified from OxIDE:** its Gradle import, "2 problems" (`Initializer type mismatch: expected 'Int', actual 'String'`), and completion with Kotlin's details. By driver: hover in Markdown, definition. With 1 GB: 930 MB resident, first diagnostics 1.6 s.
- **For Chris:**
  - this release isn't the plain Apache-2.0 alpha the plan assumed;
  - its launcher has `--eula` (the hash of a bundled EULA, "required for bundled distributions"), but the macOS bundle has no `EULA.txt` (`--show-eula`: "Bundle is malformed"), and it ran without one;
  - it has licence-key and licence-server options, and logged "License gate: Licensed";
  - so its terms need reading before OxIDE distributes access to it. It's only downloaded with the user's consent from JetBrains' own URLs, as VS Code's extension does.

**Not done:** semantic tokens from IntelliJ's highlighting, quick-fixes as code actions, formatting, rename and find usages (later); progress for a download beyond its start and failure notices; Windows' `intellij-server` launcher name is assumed (`.exe`), not checked.

### D-464 · JVM, milestone 3: the Gradle profile and run type

The fourth of ADR 0019's milestones.

**The Gradle run configuration type** (`oxide-lang-java/src/run.rs`; a language's run templates, ADR 0011)
- **What it runs:** tasks and arguments through the build's wrapper (`gradlew`, else `gradle`), with `--console=plain`.
- **From the gutter:** Java's and Kotlin's runnables share the key `jvm`, so both use it.
  - **A test** runs as `:app:test --tests 'pkg.Class.method' --rerun`. `--rerun` is there because Gradle skips tests it thinks are up to date; a class runs the same way with the class's name.
  - **`main`** runs as `:app:run` in a project whose build applies the `application` plugin (read from the script). Others wait for the Application type (milestone 5).
  - **The project** is the nearest build script's folder within the build (`:app`, `:libs:core`); the build is its settings' folder.
- **Test results:** a run of a test task gets OxIDE's init script (`gradle/oxide-tests.gradle`, written once to the temporary folder by content), with the configuration cache off for that run, since listeners can't be cached.
  - **The listener:** it prints `##oxide-test {json}` as each test starts and ends (result, time, the test's output and a failure's stack).
  - **Names:** `pkg.Class::method`. JUnit's `method()` loses its parentheses; a parameterized test's cases go under their method (`::positive::[1] 1`).
  - **Reruns:** rerunning chosen tests replaces `--tests`, after the test task.
- **Detection:** `gradle build` and `gradle test`, plus `gradle run` where a build applies the `application` plugin.

**`oxide-profile-gradle`** (active for Gradle settings or a build script; a file opens its build)
- **The model:** OxIDE's init script (`gradle/oxide-model.gradle`), run by the wrapper with `-q --no-configuration-cache -Doxide.model=true help`. Once every project is configured, it prints `##oxide-model {json}`:
  - each project's path, folder and known plugins;
  - the application's main class and the Java toolchain;
  - source sets' Java, Kotlin and resource folders;
  - declared dependencies by configuration, with catalog versions filled in;
  - tasks with their groups.

  Nothing is resolved or compiled; it took 0.35 s on the sample with the daemon warm.
- **Sync:** on start, on demand (Sync All Gradle Projects), and when a build script, `gradle.properties`, a version catalog or the wrapper's properties change from what the last sync read (`build` and `.gradle` ignored). It shows as a step in the Build window's Sync tab; Settings ▸ Languages & Frameworks ▸ Java ▸ Gradle can turn the automatic sync off.
- **The Gradle tool window** (right, the shared tree and filter; IntelliJ's Gradle icons):
  - each project, with its kind and toolchain (`application · java 17`);
  - its tasks by group (ungrouped under "other"); Enter or a double-click runs one;
  - its dependencies, with the configuration on the right (a project dependency opens that project's build script);
  - its source sets' folders, `missing` where one doesn't exist.

  A project opens its build script.
- **Excluded:** `build`, `.gradle`, `.kotlin`. **User docs:** "Java, Kotlin and Gradle" (`docs/profile-gradle.md`): the window, sync, tasks and tests, the JDK, the servers.

**Platform:** `BackgroundTask::take_runs` (new): configurations a profile asks to run (`RunRequest`: type, name, values), run as a ▶'s, as temporary configurations.

**Also:** the .NET window had a stray doc comment left from the Go window; removed.

**Verified:**
- tests: the listener's lines, reruns' filters, runnables (projects, `:app:run` only with `application`), detection, the model's parse, which files count, `take_runs`, the window's rows and filter, and Enter running a task;
- the listener and the model script run by hand on the Gradle sample;
- headless snapshots:
  - **tests from the gutter:** "Tests failed: 1, passed: 3 of 4 tests", with a parameterized test's two cases and results in the gutter;
  - **the window:** "Automatic (Gradle)", the sync's step ("2 projects, 48 tasks", 350 ms), and the expanded tree;
  - **a task from the window**, filtered to "test": `:app:testClasses` ran.

**Not done:** Maven (milestone 4); debugging Gradle runs and the Application type (milestone 5); test runs and the model use the build's own JDK resolution, not OxIDE's JDK setting (Gradle's `JAVA_HOME`).

### D-465 · JVM, milestone 4: the Maven profile and run type

The fifth of ADR 0019's milestones.

**The Maven run configuration type** (`oxide-lang-java/src/run.rs`, beside Gradle's; ADR 0011)
- **What it runs:** goals and arguments in batch mode (`-B`), with `JAVA_HOME` set to the project's JDK (`run::java_home`). The JDK is the setting's choice; with Automatic and a `JAVA_HOME` already in the environment, that one is kept.
- **Which Maven:** the build's wrapper (`mvnw`), else `mvn` (`find_program`), else the Maven 3.9.16 that comes with IntelliJ's platform, if Java's server downloaded it.
  - That way a Java user without Maven needs nothing more, and nothing was installed to build this.
  - Its archive doesn't keep the script's executable bit, so it runs through `sh` (`mvn.cmd` on Windows).
- **From the gutter** (the `jvm` runnables, after Gradle's type, which claims files in Gradle builds):
  - **A test:** `test -Dtest=pkg.Class#method`. In a module it adds `-pl core -am -Dsurefire.failIfNoSpecifiedTests=false`: the module and what it needs from the build, and the modules without that test don't fail.
  - **A class:** the same with the class.
  - **`main`:** waits for the Application type (milestone 5).
- **Test results:** a run that runs tests (`test` or a later phase, or a `:test` goal, without `-DskipTests`) adds `-Dsurefire.reportFormat=plain -Dsurefire.useFile=false`. Surefire then prints, after each class, a line per test: its time, `<<< FAILURE!`/`<<< ERROR!` with the trace up to a blank line, or `skipped`. `SurefireTests` reads them.
  - **Nested classes:** their tests are printed under the outer class's name, so the class comes from the `Tests run: … -- in pkg.Class$Inner` summary line before them.
  - **Names:** a parameterized case (`counts(int)[1]`) goes under its method as `[1]`.
  - **Reruns** replace `-Dtest`.
  - **Not done:** reading the XML reports. The console has everything, and arrives per class rather than at the end.
- **Detection:** `mvn package` and `mvn test`.

**`oxide-profile-maven`** (active for a `pom.xml`; a file opens the outermost folder above it with one, as Java's server roots it)
- **The model** is the effective POM, `help:effective-pom -Doutput=<temp>`, read with roxmltree (pure Rust; already in the lock file).
  - **Why it:** it's Maven's own view, with parents, profiles, properties and managed versions applied; nothing is resolved or built.
  - **Other approaches:** a Maven extension (a jar to build and ship) or reading POMs ourselves (inheritance, profiles and interpolation done again, wrongly).
  - **What's read:** each module's folder (the build directory's parent), packaging, Java release (`maven.compiler.release`, else `.source`), modules, dependencies with scopes, and plugins with their prefixes and versions.
  - **Plugins' goals** come from their descriptors (`META-INF/maven/plugin.xml` in the local repository's jar, `<localRepository>` honoured), else from what their executions bind.
- **Timing, on the two-module sample:** 0.7 s with the help plugin cached, 2.7 s the first time on a single module, including the JVM.
- **Reload:** on start, on demand (Reload All Maven Projects), and when a POM or `.mvn`'s `maven.config`, `jvm.config`, `extensions.xml` or wrapper properties change from what the last reload read (`target` ignored). It shows as a step in the Sync tab. The setting is Settings ▸ Languages & Frameworks ▸ Java ▸ Maven ▸ Reload when POMs change.
- **The Maven tool window** (right, IntelliJ's Maven icons):
  - **modules:** the root first, with their packaging and Java (`jar · java 17`);
  - **the lifecycle:** IntelliJ's nine phases;
  - **plugins:** their versions, and their goals (`surefire:test`);
  - **dependencies:** their scopes; a module of the build opens its POM.

  A phase or goal double-clicked runs on its module (`test -pl core -am`; the root's in the whole build) through `take_runs` (D-464), named as IntelliJ names it, `core [test]`.
- **Excluded:** `target`. **User docs:** "Java and Maven" (`docs/profile-maven.md`).

**Verified:**
- **tests:**
  - Surefire's lines from a recorded run (a pass, a failure's trace, a parameterized case, a skip, an error, a nested class);
  - reruns' filters;
  - which arguments run tests;
  - runnables in a module (`-pl … -am`) and at the root;
  - the wrapper first;
  - detection;
  - a recorded effective POM (modules, inherited Java release, managed versions, the parent's group, executions' goals);
  - descriptors, prefixes, which files count, goals on their modules;
  - the window's rows and filter, and Enter running a goal.
- **headless snapshots, on a two-module sample with no `mvn` installed (IntelliJ's Maven ran):**
  - "Automatic (Maven)", `mvn package` suggested;
  - the window's modules, and the tree expanded with every plugin's goals from its descriptor;
  - the gutter's ▶ on a test class: "Tests failed: 1, passed: 3 of 4 tests", with `counts`' `[1]` and `[2]` under it and results in the gutter;
  - `core [surefire:test]` run from the window, filtered to `surefire:test`.

**Not done:**
- profiles (`-P`) in the window;
- the resolved dependency tree;
- the Application type and debugging (milestone 5);
- Gradle runs still leave `JAVA_HOME` alone (its toolchains choose the compiler's JDK).

### D-466 · JVM, milestone 5a: debugging with IntelliJ's debugger (user)

The debugger part of ADR 0019's last milestone.

**Chris chose IntelliJ Community's own debugger** over a standalone DAP adapter speaking JDWP: Java and Kotlin breakpoints, stepping, variables and evaluation behave as in IntelliJ.

**Where it runs: in Java's language server process**
- That process already has the project open: its modules, classes, sources and positions.
- A second IntelliJ process would have to import and index the project again, and couldn't share the server's folders (one process per folder).
- Once the project is ready, the wrapper (`servers/intellij-lsp/…/OxideDap.kt`) listens on a local port and writes `127.0.0.1:<port>` to `<system>/oxide-dap.port`. It deletes that file on start and on exit. Each connection is a DAP session (lsp4j's debug protocol).
- **lsp4j's debug jars:** the platform has them, but a plugin's class loader can't see them, so OxIDE copies them from the user's platform download beside the plugin (`server.rs`). We don't ship them.

**How a session goes**
- **The program** always waits for the debugger (`-agentlib:jdwp=…server=y,suspend=y`), and the adapter only attaches. So plain JVMs, Gradle's forked test and `run` JVMs, and Surefire's forks all work the same way. (Launching is the Application type's job, next.)
- **Attaching:**
  - `attach` waits for `configurationDone`, so the breakpoints are in first, then for the JVM to listen.
  - It then runs IntelliJ's Remote JVM Debug configuration through its debug runner and takes the `XDebugSession` it starts. The session's events become `stopped` (the reason: a step or pause asked for, else a breakpoint), `continued` and `terminated`.
  - The wait polls with a connection closed before JDWP's handshake. The JVM keeps listening after one; it prints "Debugger failed to attach: handshake failed" once, in the build's output.
- **Breakpoints** are IntelliJ's line breakpoints, of the type that takes the line (Java's, or the Kotlin plugin's for `.kt`), with conditions. OxIDE's set replaces any left in the project.
- **Threads, frames and values:**
  - **threads** are its execution stacks, named as the JVM names them;
  - **frames** are named `Class.method`, and a library's source is copied out of its jar as Go to Declaration does;
  - **variables** are its `XValue` tree as text, as IntelliJ's Variables view shows them (`{ArrayList@422} size = 1`). Its temporary "Collecting data…" is waited past.
- **Evaluation** is its evaluator. **Stepping:** IntelliJ steps the current thread, so a step's thread is made current first.

**Platform changes** (none name a language)
- **`debugServer`:** a plan's `launch` with VS Code's `debugServer` attribute (a port or `host:port`) connects to an adapter that's already running (`DapClient::connect`, a TCP connection) instead of starting one. Closing the client closes the connection.
- **`DebugPlan::hosted_by`:** a file whose language server hosts the adapter, started (`Analysis::ensure_server`) when the session starts. So debugging works with no Java file open.

**The run types' plans** (`oxide-lang-java/src/run.rs`)
- **Gradle:** a configuration that runs a test task or a JavaExec one (`run`, `…Run`) runs with `gradle/oxide-debug.gradle`. It adds the agent to every `JavaForkOptions` task on `-Doxide.debugPort`, and one test fork at a time. Other tasks are refused ("start no program to debug").
- **Maven:** a configuration that runs tests gets `-Dmaven.surefire.debug=<agent>`. Other goals are refused.
- **OxIDE chooses the port** (`free_port`). Surefire holds a fork's output, including the agent's "Listening…" line, back until the run ends, so the port can't be read from the output.
- **When to attach:** `waits` is `jvm_starting`: the agent's line, Surefire's ` T E S T S` banner, or Gradle's `> Task :app:test`/`:run`. `launch` waits up to 5 minutes for the server's address (a first import takes a while) and attaches through `debugServer`.
- **The adapter contribution:** language `jvm`, for `.java`, `.kt` and `.kts` breakpoints.

**Measured**
- **Driven over DAP** against the server, on the Maven sample (`shop.app.Main`, a breakpoint on line 8):
  - the server ready 3.3 s after start (the project already imported);
  - stopped 0.8 s after `attach`;
  - then threads (`main`, …), the frame `Main.main`, locals (`args={String[0]@420} []`, `cart={Cart@421}`), a child (`items={ArrayList@422} size = 1`), `cart.size()` evaluated to 1, a step to line 9 or 10, and continue to the program's exit (`terminated`, exit 0).
- **Headless OxIDE snapshots**, each started from the test's line in the gutter:
  - **a JUnit test in the Maven sample:** stopped at `CartTest.adds:13`, with `this` and `cart` and their inline values;
  - **a Gradle test** (`AppTest.fails:16`, "Test worker"): stepped to 17 and resumed to the end ("BUILD FAILED": the test fails on purpose); the session ended and no test JVM was left;
  - **a Kotlin test** in a Kotlin Gradle build (`CartTest.adds:10` in `CartTest.kt`).
- **Tests:**
  - `DapClient::connect` against a local listener (an answer read, the connection closed on drop);
  - `jvm_starting`'s lines;
  - Gradle's and Maven's plans (the port, both init scripts, `hosted_by`, Surefire's option, refusals).

**Not done**
- the Application type (next);
- exception breakpoints, log points, setting values, hot swap, smart step into;
- several test JVMs in one run: only the first is attached to;
- the debugger needs Java's server, so the platform download and a JDK 25+, even for Kotlin-only builds.

### D-467 · JVM, milestone 5b: the Application run type; files made while IntelliJ wasn't watching

The last of ADR 0019's milestones.

**The Application type** (`oxide-lang-java/src/run.rs`), IntelliJ's
- **Fields:** main class, module (a Gradle project path or a Maven module folder), source file (for a program outside a build), program arguments, VM options and working directory.
- **The gutter's ▶** on a `main` makes one, unless the Gradle type takes it (a project with the `application` plugin keeps `:app:run`).
- **The main class** comes from where the `main` is (`main_class`): the enclosing types, joined with `$`, in the file's package.
  - A Kotlin top-level `main` is its file's class (`MainKt`), or the class its `@file:JvmName` names.
  - An object's or companion's `@JvmStatic main` is its class's.
  - A Java compact source file's is the file's name.
- **How it runs:** by the build tool, so the classes are built first, as IntelliJ's "delegate to the build tool". It's one command each (no "before launch" step in the platform).
  - **Gradle:** `gradle/oxide-run.gradle` registers `oxideRun` in the project, a JavaExec task on the main source set's runtime classpath, on the Java toolchain. It gets the main class, arguments and JVM options as JSON system properties, with `-q` unless debugging.
  - **Maven:** `exec:exec` can't do it: with `-am` it runs on the upstream modules too. So `maven/OxideRun.java` runs with Java's source launcher. It runs `compile dependency:build-classpath` (`-pl module -am`, the classpath into a temporary file), then `java -cp <module>/target/classes:<classpath> Main` with its input and output, and passes on the exit code. It works the same on every OS, and Java is there by definition.
  - **Outside a build:** `java File.java` (Java's source launcher).
- **Debugging:** the same command with the JDWP agent: Gradle's through the debug script (D-466), the others in the VM options. Then D-466's attach.

**Fixes found on the way**
- **JVM options were set, not added:** the run script set `jvmArgs`, which replaced the debug script's agent, so the program didn't wait. It adds them now.
- **A program that doesn't wait no longer hangs the session:** if the waiting program ends before the adapter has answered `launch`/`attach`, the session ends with "The program ended before the debugger attached" (`BuildMsg::HostEnded`, platform). Closing the connection also ends the adapter's wait.
- **The breakpoints race:** OxIDE sends `configurationDone` right after its `setBreakpoints` requests, before they're answered. The adapter could attach before the breakpoints were in, and a short program finished first. Breakpoint changes now run on one queue, and attaching waits for it. (The DAP test driver waited for each answer, which hid this.)
- **Files made while IntelliJ wasn't watching:**
  - **The symptom:** a Kotlin file created after the server imported the project was in its file system once refreshed, but not in its indexes, even after restarts, so its facade class (`ThirdKt`) wasn't found and its breakpoints never hit.
  - **The cause:** headless, no file watcher runs.
  - **The fix:** before breakpoints and attaching, the adapter refreshes the project's content roots from disk once a session, and reindexes each breakpoint's file synchronously (`requestReindex`, then `ensureUpToDate` of the stub index for that file).
  - **Confirmed:** IntelliJ's `findClass("demo.ThirdKt")` was false before and true after.

**Verified**
- **Tests:**
  - main classes (Java nested, a compact source file, Kotlin top-level, `@file:JvmName`, an object, a companion);
  - the commands for Gradle (the task, arguments as JSON, `-q`, the debug port), Maven (the launcher, `-pl app -am`, `build-classpath`, the agent, the main class last) and a single file;
  - the ▶'s values.
- **Headless snapshots, run:**
  - `shop.app.Main` in the two-module Maven sample ("items: 1", exit 0);
  - a Kotlin `main` in a Gradle build without the `application` plugin ("kotlin items: 1");
  - `Hello.java` outside any build ("hello, single file").
- **Headless snapshots, debugged:**
  - the Maven `main` stopped at `Main.main:8` with `args` and `cart`;
  - Kotlin `main`s stopped at `MainKt.main:5`, `ThirdKt.main:4` and `FourthKt.main:4`. The last two were made after the import; `Fourth.kt` stopped on its first try with the fix.

**Not done**
- the IntelliJ server's other features still don't see files changed outside it until it refreshes. The LSP side sees documents as they're opened, but references to new files may miss. **Worth a look:** a file watcher, or a refresh when OxIDE's watcher reports changes.
- an Application in test sources (main source set only);
- Spring Boot and other application types;
- JUnit runs without a build tool.

### D-468 · Chat messages no longer cut off at their foot; the log fades out under Jump to Latest (user)

- **What (Chris):** "Occasionally chat messages are cut off. Can we avoid that?" And: the gap between the composer and the chat log, where Jump to Latest appears, should be a faded gradient rather than a solid colour.

**The cut-off**
- **The cause:** an embedded `DocPopup` (every chat message) was measured at the width layout offered, often fractional (234.7 px), but layout rounds frames to whole px, so its frame could come out up to a px narrower (234). `draw` wrapped the text again to the frame's width; a line that fitted at 234.7 then wrapped, so the text was a line taller than the height it had been given, and its last line was clipped.
- **The fix:** in place, it measures at the width rounded down to a whole px, and `draw` keeps the measured lines for a frame from that width to a px wider (rounding can only make it that much wider), wrapping again only when the width really changed.
- **Reproduced first:** a test lays one out at fractional widths, 200 to 420 px in 0.3 px steps, 0.7 px from the left. It failed before the fix (at 235.4: 132 px of text in a 116 px frame).

**The fade**
- **`ScrollView::fade_bottom(h, colour)`:** content fades out into the colour over the bottom `h` px. Each device pixel's row is a quad, eased (smoothstep), solid over the last quarter, on a layer of its own so it covers the content's text. The band is left out of blits and repainted with each scroll, like the top hairline (D-433). The chat uses 44 px of `theme::BG`, and the log's document has 44 px of padding at its end, so at the end nothing is faded.
- **The pills and Jump to Latest** moved from the dock (under the log, on a solid background) into a row laid over the log's foot: the log and that row share a column (`log_area`), and the row is pulled up by its height and 6 px under it with a negative margin, so it takes no room. (D-265 kept it off the log because the log is blitted as it scrolls; the band isn't blitted now.) It sits above the queued prompts now, not below them.
- **Absolute positioning didn't work for this:** a `bottom` inset on an absolutely positioned child in a nested panel was resolved against the window's height, not the parent's, so the row landed below the window. The negative margin avoided it. The kit's absolute layout isn't fixed here. **Worth a look** if something else needs a bottom inset.
- **`Panel::pass_through()`:** the mouse goes through the panel but not its children. `hit_node` doesn't return a widget whose `hit_testable` is false (it only skipped such overlays before), though its children can still be hit. So a trackpad scroll beside Jump to Latest still scrolls the log, and a click on it is still its.

**Verified**
- **Tests:** the cut-off test above; a `ScrollView` test (the band is out of the blit's rect, a button over it is hit, a scroll beside it reaches the view and scrolls it 30 px).
- **Snapshots:** a stand-in `claude-agent-acp` on `PATH` replying with 14 paragraphs. At the end, nothing is faded. For the faded state the log was kept from following its end and Jump to Latest forced on (both temporary, reverted). The 11th paragraph fades out behind Jump to Latest above the composer.
- **Not verified live:** the snapshot's `scroll:` step never reached the tree in the chat (`WidgetTree::scroll` wasn't called), so scrolling up was simulated as above rather than driven.
- **Checks:** fmt, clippy, all tests, `ui-spike` and `kit-spike --verify-partial` (0 differing pixels). `editor-spike --verify-partial` fails at "`*/` recolours the rows below it (0 rows)", a syntax step. The working tree also held another session's uncommitted changes to every language crate and `oxide-lsp`. Turning off the hit-test change doesn't change the failure, and nothing here touches syntax or the editor.

### D-469 · Table cells keep their text inside; language pages have their languages' icons in the docs' sidebar (user)

- **What (Chris):** "some tables allow text to go outside of a cell. We need to fix that. Also can we use proper language icons in the 'Languages' section of the docs in the sidebar."

**Tables (`DocPage`'s Markdown, D-269)**
- **The cause:** a table too wide for its room shrinks its columns (each at least 60 px) and wraps their cells. But a word longer than its column (a path, a URL, an identifier in backticks) had nowhere to break, so it ran on into the next cells. Reproduced first: a cell's text ending 300 px past its 60 px column.
- **The fix:**
  - Cells are shaped with `TextSystem::prepare_block_breaking_words`, which is parley's `OverflowWrap::BreakWord` (CSS's `overflow-wrap: break-word`): a word breaks only where it can't fit a line of its own. Prose elsewhere is unchanged.
  - Each cell's text is drawn clipped to its column, a backstop for anything that still doesn't fit.
  - Columns at their natural widths are each rounded up to a whole px. They were checked against the room before rounding, so a table could come out a few px wider than its room. Now the rounded sum is checked.
- **Test:** the table with long words at 120 to 700 px: every cell's text ends inside its column, and the table fits wherever its columns' minimums do.

**The sidebar's icons**
- **How:** a page's front matter may name a file (`icon: main.rs`), and the sidebar shows the icon OxIDE gives that file (`language::icon_for_name`, the languages' contributed icons). The platform still names no language, and a plugin's page can do the same. `DocPage::icon` is kept in the export agents read too. `NavItem` now keeps its own `Icon` (it took `&'static`).
- **The pages:**
  - Rust and Cargo: `main.rs`
  - JavaScript and TypeScript: `index.ts`
  - Swift: `main.swift`
  - Go: `main.go`
  - C# and .NET: `Program.cs`
  - Java, Kotlin and Gradle: `Main.kt`, Kotlin's icon, so it differs from Maven's
  - Java and Maven: `Main.java`

  Languages and profiles keeps its script icon.
- **Verified:** a parse test; `oxide-app`'s docs test checks every page's icon is one a language contributes, and that there are at least seven. Not seen on screen: snapshot input reaches only the main window, not the Documentation window, so I couldn't scroll its sidebar to the Languages section.
- **Checks:** fmt, clippy, all tests, `ui-spike` and `kit-spike --verify-partial` (0 differing pixels).

### D-470 · An outline of the page beside it in the Documentation window (user)

- **What (Chris):** "a sticky sidebar on the right with the headings so we can scroll to the appropriate section - some of those docs are quite large."
- **Layout:** the page's area is a row: the page's scroll view, then a 220 px column, **On this page**, outside the scroll view, so it stays put without anything sticky to work out. It lists the page's `##` and `###` sections (`Docs::sections`), `###` indented, each cut with "…" to its width (`kit::widgets::elide`, now public) with the whole heading as its tooltip.
- **A click** asks for `#anchor`, the same request as a link to a section of the page, which scrolls there once it's laid out.
- **The section being read** is marked: its stretch of the rail on the left is the accent, 2 px, and its text is brighter and medium weight. It's the last section whose heading is above the view's top, give or take 48 px. Once the page is scrolled to its end it's the last section, which may never reach the top. It's worked out in `poll` only when the scroll offset or the page changed (`DocPopup::heading_top` per item), so a still window does nothing. The marked item is revealed if the outline itself scrolls.
- **When it shows:** for pages with two sections or more, while the page keeps at least 620 px beside it. The window's smallest width hides it; its default (1240 px) shows it.
- **Verified:**
  - **Test** (`the_documentation_outline_follows_the_page`): the Git page's outline shows with the first section marked at the top. A click on the third scrolls the page and marks only it. At 800 px wide the outline goes, and at 1240 px it's back.
  - **Layout:** the docs tests under `OXIDE_VERIFY_LAYOUT=panic`.
  - **Snapshot:** the welcome page with the outline at the right.
  - **Checks:** fmt, clippy, all tests, `kit-spike --verify-partial` (0 differing pixels).

### D-471 · Roomier Markdown tables by default; `DocPopup::dense()` keeps the tight ones (user)

- **What (Chris):** "an option for markdown component to have a 'dense' mode - that should make the table look like what it does now. By default let's increase the padding and also increase the rounding of the table."
- **Default:** a cell's padding goes from 8×4 px (across, down) to 12×7, and the table's corners from 3 px to 8. The header's fill is the table's rounded shape clipped to the header's rows: a plain rectangle squared off the rounded corners, which showed at 8 px.
- **`.dense()`:** 8×4 px and 3 px, as before (`TableLook`, `TABLE`, `TABLE_DENSE`).
- **Where:** nothing uses dense yet. Chat messages, the Documentation window, Markdown previews and the editor's documentation popups all get the roomier tables. Dense is there for wherever the room is tight, so the popups may want it; that's for you to say.
- **Kitchen sink:** the Markdown page's playground has a Dense toggle, and its code shows `.dense()`.
- **Verified:**
  - **Test:** the same table is 24 px wider (three columns) and 18 px taller (three rows) by default than dense, and dense's corners are tighter. The earlier table tests pass with the new padding.
  - **Snapshots:** the kitchen sink's Markdown page, default and Dense: the rounded header, and the old look when dense.
  - **Checks:** fmt, clippy, all tests, `kit-spike --verify-partial` (0 differing pixels).

### D-472 · Table cells keep their words whole where they can (user)

- **What (Chris):** "Please prevent words from being broken onto multiple lines, if possible" (after D-469 let a word too long for its column break inside the cell).
- **Before:** a squeezed table gave each column at least 60 px and shared the rest by how much more each wanted. A column with a long identifier could get less than the identifier, which then broke, even when shrinking the prose beside it would have kept it whole.
- **Now:**
  - **Room to keep every word whole:** each column's least width is its longest word (`TextBlock::content_widths`, parley's min-content width; `OverflowWrap::BreakWord` doesn't lower it, so it's the longest word, padded), and the rest is shared as before. Nothing breaks inside a word.
  - **No room for that:** words have to break somewhere. Each column gets at least 60 px (or its longest word if less), and the rest is shared by how far each is from its longest word, not from its one-line width, so as few words break as the room allows. D-469's word breaking and clipping still apply.
  - **Rounding:** the widths each column aims for are whole px, like their minimums. A column whose text is one word aimed a fraction below its minimum and was floored a px short, breaking the word. The test caught it.
- **Test:** a setting's key in code beside a sentence. From 351 px (the key's 266 plus the prose's longest word, 85) the key stays on one line and the sentence wraps. At 280 px the key breaks into two lines and the table still fits. The D-469 tests still pass.
- **Not seen on screen:** the tables with long keys are in the Documentation window, which snapshot input can't reach (D-469); the tests lay the tables out directly.
- **Checks:** fmt, clippy, all tests, `kit-spike --verify-partial` (0 differing pixels).

### D-478 · Java's server sees files changed on disk (committed as D-468, then D-475: numbers already taken)

**The problem**
- Headless, IntelliJ runs no file watcher, so Java's server (D-463) saw only the documents OxIDE opened.
- Files created, changed or deleted by other apps (git, a code generator, a build) were missed until the server's own refresh found them, and sometimes not even then.
- **What it broke:** D-467 found it through a Kotlin file whose breakpoints never hit. Here it showed in diagnostics: a class made in a new file stayed "Cannot resolve symbol", and a deleted class stayed resolvable, across restarts.

**Platform: `LanguageServer::watch_files`** (opt-in; `oxide-lsp`'s `did_change_files`)
- **What it does:** a server that asks for it gets the project watcher's batches (D-117; excluded folders already left out) as `workspace/didChangeWatchedFiles`. Each path is changed (2), or deleted (3) if it's gone, without registering. Only Java's server asks.
- **Why not the standard route:** that's to declare `didChangeWatchedFiles` with dynamic registration and match servers' globs. It would change how rust-analyzer, gopls and the TypeScript servers watch files (rust-analyzer stops watching itself when the client offers to), and I can't verify all of them here.
- **Revisit:** if another server needs watching, do the standard route.

**The wrapper** (`servers/intellij-lsp`)
- **A change while it runs:**
  - those files are refreshed (a deleted one's folder);
  - a document that holds unsaved text from OxIDE is left alone, unless the disk now has the same text (OxIDE saved it), in which case it's saved as is;
  - files that exist are indexed again, with the stub index brought up to date for them once indexing allows;
  - then `workspace/diagnostic/refresh`, so OxIDE pulls diagnostics again with no edit.
- **Changes while no server ran:** on exit the server writes `<system>/oxide-last-exit`. On the next start it reconciles: files on disk modified since then, and files IntelliJ lists that are gone, go the same way. Build output and tools' folders are skipped, and nothing happens on a first run (the import indexes everything).
- **The debugger** keeps its per-breakpoint-file reindex (D-467).

**What didn't work, on the way**
- `VfsUtil.markDirtyAndRefresh` on the content roots at startup didn't notice a file deleted while the server was stopped. A root's `refresh` alone rescans only what's dirty.
- A refresh alone didn't index a file IntelliJ's own startup refresh had found, and an explicit reindex didn't help when the file was already in its VFS.
- **A permanent listener on all VFS changes broke live creations.** A create event carries no file object, and I was dropping caches from the request queue. Removed.
- **Several confusing results came from one cause:** `ensureUpToDate` throws `IndexNotReadyException` while IntelliJ is still indexing after an import, and the request queue swallowed it silently. It now runs in `runReadActionInSmartMode`, and the handler logs any failure.
- Some state left by those experimental builds behaved differently from a clean one. The results below are all from a clean server state.

**Verified** (a Gradle Java sample: `App.java` calls `Helper.help()`; `Helper.java` is created and deleted by another process)
- **Headless OxIDE runs, two rounds**, each right both times:

  | Case | Expect | Diagnostics |
  |---|---|---|
  | created while stopped | no error | 0 ("reconciled … 1 changed") |
  | deleted while stopped | the error | 1 |
  | created while running | the error clears, no keystroke | 1, then 0 |
  | deleted while running | the error appears | 0, then 1 |

- **The first import:** a file created during it (when the failure above showed) cleared the error.
- **Timing:** reconcile took 30–60 ms with a change, 2–3 ms without (a small sample).
- **The debugger:** a Kotlin file made after the import (`Fifth.kt`) stopped at its breakpoint.
- **Tests:** the notification's parameters.

**Not done**
- other servers' file watching (see above);
- a server that crashes writes no exit time, so its next start skips the reconcile;
- large projects: the reconcile walks the project on disk at start; not measured beyond the sample.

### D-473 · Squeezed tables fill their room, wrapping the long column; `#section` jumps land after the outline settles (user)

- **What (Chris):** in "The .NET tool window" section, the table broke "A project" and "A package" onto two lines. "I think the table should be allowed to take up the full width of the container if necessary, but line breaking should be preferred for the obviously longer column."

**Column widths: water-filling (`fill_columns`)**
- **Before:** room past each column's minimum was shared in proportion to how much more each wanted. "A project" wanted a few px more than its longest word and got a sliver of that, so it wrapped, while the description took nearly all the room.
- **Now:** one cap is found (a binary search) such that every column gets what it wants up to the cap, but never less than its minimum, and the widths add up to the room. A column wanting less than the cap keeps all it wants; only the longest are held to it and wrap. What whole-px rounding leaves over goes a px each to the held columns, widest first, so a squeezed table is exactly as wide as its room. A table that fits at its natural width is unchanged; it doesn't stretch.
- D-472's order still holds: words whole first. Under about 310 px, the .NET table's description needs its whole width for `Directory.Packages.props`, and "A project" wraps then.

**A table stuck at a popup's width**
- **The cause:** a laid-out table was kept for any width at least as wide as itself, which is right only when its columns are at their natural widths. While measuring, the Documentation page's body is laid out once at a popup's 560 px. Once squeezed tables filled their room exactly, that layout counted as "holding" and was reused at the real width (the table 560 px wide in a 653 px column).
- **The fix:** `lay_out_table` says whether its columns are at their natural widths, and only then is the layout kept.

**Jumps to a section, and the outline (D-470)**
- **Seen in the snapshot:** the page opened on `#the-net-tool-window` scrolled about 34 px short of the heading, and the outline marked the section before it.
- **The cause:** a fresh window hasn't been laid out when the page is shown, so the outline starts hidden (no room measured) and the page is 780 px wide. The jump used that layout's headings. Then the outline appeared, the page narrowed, and its text reflowed.
- **The fixes:**
  - `poll` holds a pending jump while the outline has just been shown or hidden (`follow_outline` says so) and tries again next frame.
  - The marker is keyed by the page's height too, so a reflow works it out again. It's also worked out again right after a jump, rather than whenever something next brings a frame.
  - `DocPopup::heading_top` answers only once laid out at the width it's drawn at.

**Verified**
- **Tests:**
  - The .NET table at 340 to 780 px: the first column's cells are one line each, and the table is exactly the room's width.
  - Laid out at 560 px, then 700: 700 px wide (560 before the fix).
  - The outline test: opening a fresh window on the Git page's third section marks that section. With the hold turned off it marked the one before it.
- **Snapshot:** the Documentation window opened on the .NET section (the start page changed for the shot, then reverted). The heading is at the top and marked in the outline, the table is the column's full width, and "A project" and "A package" are on one line.
- **Checks:** fmt, clippy, all tests, the docs tests under `OXIDE_VERIFY_LAYOUT=panic`, `kit-spike --verify-partial` (0 differing pixels).

### D-474 · A chat's tab shows when it needs you; Agent Sessions shows each session's state (user)

- **What (Chris):** "a 'needs' input state to chat tabs in tab lists, so we can show that we need interaction. Also let's please show the state of a chat in the Agent Sessions tree."
- **The state (`agents::ChatState`):**
  - **Needs input:** a question (D-322) or a plan to review (D-323) waits, or the log holds a permission request or question unanswered during a turn. One left from a replayed session doesn't count. Waiting for you wins over working, since the agent's turn is still under way while it asks. The log is scanned only when its version moves on (`Chat::unanswered`).
  - **Starting:** `session/new` or `session/load` under way.
  - **Working:** a turn under way.
  - **Idle:** otherwise.
- **Tabs (platform):** `TabItem::needs_input`: a still 8 px dot in a new colour, `theme::ATTENTION` (`ui.attention`: `#e8913a` dark, `#d9731c` light, an orange near the warning's), in the spinner's room and instead of it. Nothing redraws on a timer for it, as idle must stay near 0% CPU. Its accessible label adds "(needs input)". The editor area carries it as `EditorDoc::needs_input`, from `Agents::tab_states` (now with a third value).
- **Agent Sessions:** an open session's row has its state beside its time: "Starting" and "Working" muted, "Needs input" in `ATTENTION`. Closed and idle sessions show nothing there. A new `TreeView::set_node_detail_colors` colours single cells over their column's. The tree is rebuilt only when a state changes (`Agents::shown_states`).
- **Kitchen sink:** the Tabs page's states include a tab needing input (README.md), with the code for it, and a do.
- **Asked, not decided:** the colour (orange, near the warning's) and the dot (still, where the spinner goes) are my choices; easy to change.
- **Verified:**
  - **Tests:**
    - A tab needing input while also working: the spinner's room, one dot in the attention colour inside it, and no timer.
    - End to end with a stand-in agent asking a question: the tab's state is (not working, needs input), the session's is Needs input, and once answered and the turn done, both are idle.
  - **Snapshots:**
    - The kitchen sink's tabs, with the dot on README.md.
    - The app with a stand-in agent: a session working shows "Working" in Agent Sessions and a spinner on its tab. A session asking "Which layout?" shows "Needs input" in orange and an orange dot on its tab.
  - **Checks:** fmt, clippy, all tests, `kit-spike` and `ui-spike --verify-partial` (0 differing pixels).

### D-476 · Exception breakpoints, Set Value, log points and hit counts with IntelliJ's debugger

The small debugger features left out of D-466.

**Exception breakpoints** (platform: none name a language)
- **The contribution:** an adapter contribution lists its exception breakpoints (`DebugAdapter::exception_filters`, `ExceptionFilter`: DAP's `exceptionBreakpointFilters`, each with an id, a label and its default).
- **The model:** `Breakpoints::exceptions` holds them on or off. They're saved as the workspace's `debug.exceptions` (by `adapter/filter`), and kept while an adapter isn't contributed.
- **View Breakpoints** lists them after the line breakpoints, each with a checkbox.
- **The session** sends `setExceptionBreakpoints` after the line breakpoints, and again when one is turned on or off (`Debug::exceptions_changed`).
- **Why a contribution and not the initialize answer:** the filters are known from the contribution before any session, so they can be set first.
- **Java's** are "uncaught exceptions" and "caught exceptions", both off by default. The wrapper sets IntelliJ's default "Any exception" breakpoint from them (`NOTIFY_UNCAUGHT`, `NOTIFY_CAUGHT`). A stop there is reported as `exception`, with the exception's class, and IntelliJ shows the exception first in the Variables tree.

**Set Value**
- **The UI:** IntelliJ's F2 in the Variables tree (`debug.setValue`) opens an `InlineEdit` over the value; the tree remembers where each drawn row's value starts. Enter sends `setVariable` to the row's parent (`parent_ref`: the row one level out above it, else the locals scope), when the adapter says `supportsSetVariable`. The answer updates the row.
- **The adapter:** uses IntelliJ's `XValueModifier`. A value knows whether it can be set only once its presentation has been computed, so it's presented first; until then it said "can't be set".

**Log points and hit counts** (OxIDE already had them; the adapter now takes them)
- **Log points:** a log message's `{expression}`s become a Java expression IntelliJ evaluates and logs (`"added " + (i)`). The breakpoint doesn't suspend, and IntelliJ's log lines come back as `output` events.
- **Hit counts:** a hit count is IntelliJ's pass count.

**Verified** (headless OxIDE on the Maven sample's `Main`)
- **Log points:** a log point in a loop printed "added 0, size 0" to "added 2, size 2".
- **Set Value:** at a breakpoint, F2 on `n`, typed `42`, Enter; the program printed "items: 42".
- **Caught exceptions on:** it stopped in `Integer.parseInt:529` (the JDK's source, read-only), with the `NumberFormatException` first among the variables.
- **Uncaught only:** it passed the caught one and stopped at the `throw` on line 14.
- **View Breakpoints:** both rows, as saved.
- **Tests:** the rows, toggling them, saving and loading them; Set Value's parent.

**How this was built:** another session was committing to `phase-4` at the same time, with unfinished changes in shared files. This work was built and checked in a separate worktree (`git worktree --detach`, its own target folder), and committed by staging only its own hunks.

**Renumbered:** "Java's server sees files changed on disk" was committed as D-468, a number another entry already had. It's D-475 now, in its entry and in the code's comments.

### D-475 · Blame's labels smaller and white; its column slides open and closed (user)

- **What (Chris):** "make the text in git blame in the gutter smaller (same as line number) and white, not gray", "revealed with an animation (slide out, and text fade in, then reverse for hide)".
- **Labels:** in the line numbers' style (the editor's font, 2 px smaller, D-242), centred in the row as the numbers are, in `theme::TEXT` (the editor's text colour) instead of `TEXT_MUTED`. The column's width is the widest label's characters at a character's width in that size, measured by shaping (`measure_cell`, beside `char_w`). Scaling the text's width down was a little short of the font's rounded advances, and cut the widest label's last letter ("Chri").
- **Animation (`EditorView::step_annotations`, motion token `BLAME`, 220 ms, in `CATALOGUE`):** shown, the column's width eases from 0 to full (`EASE_RESPOND`, the text moving right with it) and the labels fade in (`EASE_FADE`) over the last 55% of it. Hidden, the reverse: the labels fade, then the column closes, and they're dropped only once it's shut. `set_annotations` sets where it's going; the workbench starts the editor's animation (`tree.start_animation`). `motion::instant()` makes it immediate. The editor repaints whole each frame of it, as its text moves.
- **Verified:**
  - **Test:** closed at first; 30% in, part open with the labels not yet showing; then fully open and opaque. Closing, the labels stay while it shuts, then go. Instant motion opens and shuts it at once.
  - **Snapshots:** a temporary repository with two authors: the labels white in the numbers' size, "Chris" whole; and closed again after a second toggle. A snapshot is taken after its wait, so it shows where each animation ends, not its frames; the test covers those.
  - **Checks:** fmt, clippy, all tests, `kit-spike` and `ui-spike --verify-partial` (0 differing pixels). `editor-spike --verify-partial` still fails at its "`*/` recolours" syntax step, as since D-468, before any annotation step.

### D-477 · JetBrains Runtime for Java's server when there's no JDK 25 (user)

**The problem:** IntelliJ's platform needs Java 25 or newer. Without one installed, Java's language server (D-463) and its debugger (D-466) didn't start.

**Chris chose:** offer to download JetBrains Runtime, only when no JDK 25+ is found. An installed one is still preferred. The other options were always downloading it, or leaving it as it was.

**The build:**
- JBR 25.0.5.1 b635.102 (2026-11-22), the line IntelliJ 2026.3 bundles.
- Its plain build: no JCEF, since the server is headless.
- For macOS, Linux and Windows on arm64 and x64; about 80–104 MB each.
- Pinned with JetBrains' SHA-512 checksums.

**Platform** (none name a language)
- **`LanguageServer::runtime_download`:** a download a server runs on when the machine has no runtime for it (`None` when there's one). `Analysis::server_for` now takes a server's downloads in turn: its own, then its runtime. Each is asked about, fetched and remembered under its own consent key (`download_known` by server and key, no longer by server).
- **`DownloadFile::sha256` is now `checksum`:** SHA-256, or SHA-512 when it's 128 digits (`downloads::digest`). JetBrains publishes only SHA-512s, and downloading every platform's archive to compute SHA-256s would have been 600 MB for nothing.

**Java** (`server.rs`)
- **When it's offered:** `runtime_download` gives JBR only when no JDK 25+ is found.
- **Using it:** the server runs on the project's JDK if it's 25+, else the newest 25+ found, else the downloaded JBR (`jdk_at` finds macOS's `Contents/Home`).

**Verified**
- **The macOS arm64 archive:** it matched the pinned SHA-512; one top folder with `Contents/Home`; `release` says 25.0.5.1; `java -version` is JBR 25.0.5.1.
- **The server on that JBR:** driven over LSP and DAP on the Maven sample: the project opened and indexed, a breakpoint stopped, variables, evaluation, a step.
- **Tests:** SHA-512 digests; the workspace's tests pass.
- **Not tried:** the consent dialog and download inside OxIDE on a machine without a JDK 25. This one has JDK 27, so the runtime isn't offered here. That path is the same code as the platform's download (D-463), now in a loop.

**Renumbered:** "Java's server sees files changed on disk" became D-475 in D-476, a number another entry took at the same time. It's D-478 now.

**Also tried, and reverted:** attaching with IntelliJ's own polling (`DefaultDebugEnvironment` with a poll timeout) instead of probing the port, which prints "Debugger failed to attach: handshake failed" once in the program's output.
- IntelliJ polled ("Debugger is waiting for application to start"), connected once the JVM listened, and then neither the attach nor the program went on.
- The probe stays, and the line with it.

### D-479 · Debugging several test JVMs in one run; a session ends with its program

**The case:** a run that starts several JVMs: Maven's tests across modules (from the build's root, or `-pl … -am`), several Gradle test tasks. They start one after another, each waiting on the same port (OxIDE's, D-466). Before this, only the first was debugged: the session ended with it, and the next JVM waited forever.

**How it works now**
- **The adapter:** when IntelliJ's session ends (the JVM went), the same DAP session waits for the next JVM on the port and attaches to it, saying so in the Console. It ends only when OxIDE closes it.
- **The breakpoint listener** now lives as long as the DAP connection; it used to be tied to the project's lifetime, so each session left one behind.
- **OxIDE ends the session when the waiting program, the build tool, exits** (platform, `debug.rs`): "The program ended". That covers one JVM or several.
  - **What's watched:** the process's exit, every 300 ms, not the end of its output. Maven's forked test JVM kept the output pipe open after Maven exited, so the end of output never came.
  - A program that ends before the debugger attached still ends the session with its own message (D-467).
- **Gradle debug runs add `--no-parallel`,** so projects' test tasks run one at a time and don't both wait on one port.
- **Why not child sessions:** they can't overlap here (one port, one JVM at a time), so the Debug window shows one program at a time. Debug-window child sessions would be needed only for JVMs running at once, which these runs don't start.

**Verified** (headless OxIDE on the two-module Maven sample, a configuration `test -Dtest=CartTest#adds,MainTest` with a breakpoint in each module's test)
- It stopped in `core`'s `CartTest`; Resume; it stopped at `MainTest.appCart:12` in `app`'s JVM. The adapter logged two attaches.
- Resume; Maven printed BUILD SUCCESS, and the session ended ("The program ended", the toolbar off).
- A single Gradle test: stopped, resumed, and the session ended with Gradle.
- The workspace's tests pass.

**Not done**
- JVMs running at the same time (parallel forks, or `maxParallelForks` above one): Gradle's is set to one and `--no-parallel` is added, but Maven's `forkCount` above one isn't changed.
- Changes to a POM aren't imported again by Java's server (a new test dependency stays unresolved there until it reimports).

### D-480 · Reload Changed Classes (hot swap) with IntelliJ's debugger (user)

Chris asked for hot swap (with several test JVMs, D-479) once the small debugger features were done.

**Platform** (none name a language)
- **`DebugPlan::reload`:** a build that brings the program's code up to date while it runs.
- **Reload Changed Classes** (`debug.reloadClasses`, in the Run menu, no key, as IntelliJ's) runs it on a worker, with its output in the Console. It's enabled while a session with a reload build runs or is stopped, and not already reloading.
- **Then the adapter is asked:** the custom DAP request `reloadChangedClasses`, as DAP has no standard one. Its answer (`reloaded`, `messages`, `failed`) is said in the Console and as a notice. A failed build stops there.

**Java**
- **The reload build:** Gradle's `classes testClasses` (every project), or Maven's `compile test-compile` on the project's JDK. A program run from its source file has none.
- **The adapter:** finds the build's class folders (`build/classes/<language>/<source set>`, `target/classes`, `target/test-classes`). IntelliJ's `HotSwapManager` scans them for classes changed since the session began or the last reload, and reloads them; its messages (a change the JVM can't take) come back.
- **Why not IntelliJ's own Reload Changed Classes:** it relies on IntelliJ's compiler having built the classes. Here the build tool builds them, and the scan takes its output folders.

**Verified** (headless OxIDE)
- **Maven:**
  - stopped in `Main` before `int n = cart.size()`;
  - another process changed `Cart.size()` to return ten times the count;
  - Reload Changed Classes: "Reloaded 4 classes" (Maven's compile rewrites every class file, so all four were redefined), then Resume;
  - the program printed "items: 30", where it had printed "items: 3".
- **Gradle:** stopped in a test; `App.getGreeting()` changed on disk; reloaded while Gradle's test build still ran. The adapter reloaded 1 class (Gradle compiles incrementally); the second build didn't block on the first.
- **Tests:** the reload builds for Gradle and Maven, and none outside a build.

**Not done**
- IntelliJ's options for reloading (reload automatically after a build, ask about frames that need to be dropped);
- dropping frames to re-enter a changed method.

### D-481 · Usages and authors over declarations (IntelliJ's code vision) (user)

(Written as D-476, which another session's entry had taken meanwhile.)

- **What (Chris):** "can we have the 'x usages, (person icon) Contributor' that we get in IntelliJ?" **Asked:**
  - **Where:** above each declaration, as IntelliJ's default, rather than at the line's end. Chosen: above, though the editor had no non-text rows.
  - **Which declarations, and where counts come from:** the Structure window's, counted by the language server.
- **The row map (`oxide-text`):** `Region::above`, rows before a line's text. `Folded::row(line)` stays the text's row; `hint_at(row)` names a hint row's line; `above(line)`. Regions on one line merge their `above`, and a hidden line's hints go with it. The buffer's Up and Down go over hint rows, Up from a hinted first line to the text's start.
- **The editor:** `set_line_hints(Vec<(line, Vec<HintPart>)>)` keeps them by markers, as a row each (none yet: an empty row). The draw loop leaves hint rows out of the text's and draws the pieces from the line's indent, in the line numbers' size, muted, the hovered one in the text's colour, an icon before its text. Each piece's x range is kept for the mouse: a hand over a piece, a click the owner's (`take_hint_clicks`), and the rest of a hint row takes no click.
- **Symbols (`oxide-syntax`):** `head_line` (taking in attribute-, annotation- or decorator-like sibling nodes just before, where a grammar has them apart, as Rust's `#[…]`), `end_line`, and `name_start` (an `Option`: a variant's node starts with its name, which was first taken for "no name").
- **Counting (`Analysis::count_usages`):** `textDocument/references` without the declaration, its places deduplicated, tagged like definition lookups. A failure is unknown, not none. Only once the server is quiescent.
- **`code_vision.rs`:**
  - **Declarations:** read again when the text version or the parse changes (`Syntax::parses`, new), each keyed by its path of labels and order among namesakes, so known counts survive edits.
  - **Counting:** within 40 lines of the view, four in flight, after 700 ms of rest (a timed redraw, no polling).
  - **Authors:** from blame through the file's hunks, most lines wins, "+N" others. Blame is asked once a session per file shown.
  - **Rebuilt:** only when what the hints show changes.
  - **Clicks:** usages place the caret on the name and run Find Usages; the author annotates the file.
- **Icon:** IntelliJ's `general/user` (Apache-2.0, credited in `icons/README.md`) as `generalUser.svg`.
- **Settings:** **Editor ▸ Inlay Hints ▸ Show usages over declarations** and **Show authors over declarations**, on.
- **Verified:**
  - **Tests:** `Folded` (hint rows with a fold and a wrapped line, a hidden line's hint, `hint_at`, `above`). Moves over hint rows. The editor: rows, the hint's indent, a click on the author's piece reported with no caret move, Down over it, a line typed above carrying it along. The Rust grammar's `head_line`, `end_line` and `name_start` (attributes, a variant, an `impl`). The author and label rules. The docs tests under `OXIDE_VERIFY_LAYOUT=panic`.
  - **Snapshots:** the axum fixture with two authors, after rust-analyzer loads. Over `AppError` (above its `#[derive]`): "9 usages 👤 Ann Lee". Its variants: "4 usages" and "2 usages" (missing until the variant fix). `into_response`: "no usages" (rust-analyzer finds no direct references to a trait impl's method). `AppResult`: "10 usages". `impl IntoResponse for AppError`: only the author.
  - **Checks:** fmt, clippy, all tests, `kit-spike` and `ui-spike --verify-partial` (0 differing pixels). `editor-spike --verify-partial` fails at its earlier "`*/` recolours" step, as before.
- **Not done:**
  - Blame isn't asked again after a commit or checkout in a session, so authors can be stale until the file is shown in a new one.
  - Clicking the author annotates the main group's active file.
  - IntelliJ's other code vision entries (implementations, inheritors, related problems) aren't here.
  - Not measured on a big file.

### D-482 · Implements / implemented markers in the gutter, and Go to Super Method (⌘U)

- **What (Chris):** "implement things like 'implements method' and 'has implementations', etc icons and actions in editor gutter for Rust."
- **Platform, not Rust:** a language contributes `HierarchyContribution` (`language.rs`):
  - `find` reads its items from the text alone: interfaces, their members (with or without a default) and implementations' members.
  - `has_default` says whether the member named on a line of any file's text has a default.
  - The workbench (`hierarchy.rs`) asks the language server about each item and draws the markers. Rust's is first (`oxide_lang_rust::hierarchy`: traits and their items, and items of `impl Trait for Type`). Others (Java, Kotlin, C#, Swift, TypeScript) can contribute the same later. Plugins can't yet: it isn't in the manifest or WIT.
- **Icons:** IntelliJ's New UI gutter icons `implementingMethod`, `implementedMethod`, `overridingMethod` and `overridenMethod` (Apache-2.0; `icons/README.md`).
  - I↑ / O↑ on an implementation's member: shown at once, since the syntax says it implements something. It turns to O↑ once the declaration it implements is found to have a default.
  - I↓ / O↓ on an interface or its member: shown only once the server finds implementations, so an unimplemented trait has none.
  - Rest the mouse on one for its meaning (a new `EditorView::set_gutter_marker_tips` and `Widget::tooltip`). Click one to jump to its one target, or to choose from the navigation chooser at the icon.
- **Asking:** a new `Goto::Declaration` (`textDocument/declaration`, advertised with `linkSupport`). rust-analyzer's goes from a trait impl's item to the trait's. Implementations use `textDocument/implementation`.
  - Questions go out in the background (`Analysis::ask`, with their own results so hover's lookups don't take them).
  - They're asked only for the file shown in each editor group, once its text has been still for 600 ms and the server is quiescent.
  - They're asked again when `Analysis::project_generation` moves: a save, or the server settling after loading.
  - An edit rescans on a worker and keeps the old answers of the items it still has (matched by interface, name, kind and occurrence) until the next round, so ↓ markers don't flicker while typing.
- **Overrides:** when a round's answers are in, the declarations' files are read on a worker (open editors' text first) and `has_default` is asked at the declaration's line.
  - Rust's `has_default` scans the text rather than the tree: the standard library's `Iterator` is now `pub const trait`, which tree-sitter-rust 0.24 doesn't parse. Its whole body came back as errors, so `size_hint` showed I↑.
  - `find` also reads `const trait` as `trait`, same length, so positions hold.
- **Go to Super Method** (⌘U, IntelliJ's GotoSuperMethod; Navigate menu and the context menu's Go To):
  - Inside an implementing member: does what its ↑ does, so the caret may be anywhere in the body.
  - Elsewhere: asks `textDocument/declaration` at the caret. "No super method found" when that's the item itself or nothing.
- **Collisions:** one icon per line; a run marker (▶) wins over a hierarchy marker on the same line. That's rare in Rust (a `#[test]` fn isn't a trait member).
- **Not done:** structs' and enums' "has implementations" markers (IntelliJ Rust shows them on traits; for types, ⌥⌘B does the job); markers on the `impl Trait for` line itself; the hierarchy contribution in the plugin manifest.
- **Verified:**
  - **Tests:** the Rust finder (traits, provided and required items, impls of `fmt::Display` and `From<u8>`, char columns after non-ASCII, `const trait`), `has_default` (bodies, `where` clauses, `[u8; 2]` in a signature, consts with and without values, associated types), the markers' descriptions, and items' identities across edits.
  - **Snapshots against the real rust-analyzer**, in a scratch Cargo project:
    - `Shape` and `area` get I↓, `name` (with a default) gets O↓, and the unimplemented `Unused` gets nothing.
    - The impls' `area` and `fmt::Display::fmt` get I↑, and `Circle::name` gets O↑. In `impl Iterator`, `type Item` and `next` get I↑ and `size_hint` gets O↑ (std's source, read from disk).
    - `fn main` keeps its ▶.
    - Clicking `Shape`'s I↓ lists both impls. Clicking `size_hint`'s O↑ opens std's `iterator.rs` at `fn size_hint`. ⌘U from inside `Square::area`'s body goes to `Shape::area`.
  - **Checks:** fmt and all tests. Clippy shows no warnings in what this changed. It still shows two warnings it already had: `needless_range_loop` in `oxide-ui`'s `table.rs`, and an unused `serde_json` in `intellij-lsp-spike`'s manifest. Both come from the newer toolchain here (Rust 1.100) and weren't touched.

### D-483 · A patched tree-sitter-rust, vendored, for the standard library's newer syntax (user)

- **What (Chris):** after D-482 found std's `Iterator` declared `pub const trait`, which tree-sitter-rust 0.24.2 can't read, Chris chose to fork the grammar rather than keep text rewrites.
- **Why a fork:**
  - 0.24.2 is the newest on crates.io, and upstream `master` doesn't read `const trait` either.
  - **Measured:** 193 of the standard library's 3,013 files (Rust 1.100) had parse errors. In them, structure, breadcrumbs, sticky headers, folding and the hierarchy markers went wrong (std's whole `Iterator` trait came back as errors).
- **What's vendored (`oxide-lang-rust/grammar/`, the D-400 recipe, now also for grammars needing OxIDE's changes; CLAUDE.md updated):**
  - `parser.c`, generated by tree-sitter CLI 0.27.2 (our runtime's version) from the modified `grammar.js`, which is kept beside it with `oxide.patch` (the change against 0.24.2's) and `tree-sitter.json`.
  - `scanner.c` and the headers, unmodified, and the MIT `LICENSE`.
  - A README saying what changed and how to regenerate.
  - `build.rs` builds it with `cc` and renames its symbols (`oxide_tree_sitter_rust…`), so a binary may also link the upstream crate.
  - `oxide_lang_rust::LANGUAGE` replaces `tree_sitter_rust::LANGUAGE`. `oxide-syntax`'s tests and `grammar-wasm-spike` keep the upstream crate. editor-spike's unused dependency on it is gone.
- **Grammar changes:**
  - `const trait`, `const unsafe trait` and `const impl`.
  - Const bounds: `[const] Trait`, `const Trait` and `~const Trait`, in bounds, in `impl …` types and after `+`.
  - `const |x|` closures, and `super let`.
  - `safe fn` and `safe static` (Rust 2024), only inside `extern` blocks (a `foreign_declaration_list` aliased to `declaration_list`), plus `unsafe static`.
  - `final fn`, and `macro` items (declarative macros 2.0) as `macro_definition`.
  - The GLR conflicts these need are declared.
  - `highlights.scm` colours `safe`, `final`, `macro` and `super let` as keywords.
- **Left out:**
  - **`auto trait`:** `auto` isn't a reserved word, and tree-sitter makes a keyword out of it wherever an item may start, which is every statement. That broke `auto.connect(…)` in wry and `if row { auto }` in our own `basic.rs`.
  - **`safe` outside `extern` blocks**, for the same reason: it broke `safe: bool` in openssl and brotli.
  - **`impl(self)` restrictions:** not attempted.
- **D-482's workaround:** the hierarchy finder no longer rewrites `const trait` before parsing. `has_default` stays a text scan, cheap and good for any source.
- **Measured** with a harness (outside the repo) parsing every file with both parsers:

  | Files | Parsed with errors: 0.24.2 → patched | Newly broken | Parse time |
  |---|---|---|---|
  | std (3,013) | 193 → 63 | 0 | 2.63 s → 2.55 s |
  | this workspace (306) | 0 → 0 | 0 | 374 ms → 372 ms |
  | `~/.cargo/registry/src` (58,646) | 2,147 → 2,137 | 0 | 49.8 s → 49.5 s |

  The generated `parser.c` is 7.3 MB (6.5 MB upstream). The first try made `safe` and `auto` keywords everywhere and broke 34 files; that's why they were narrowed as above.
- **Verified:**
  - **Tests:** every new form parses without errors, and `safe` and `auto` still work as names (parameters, fields, locals, expressions).
  - **Regeneration:** the README's steps rebuild `parser.c` byte for byte.
  - **Snapshot:** going to `size_hint` in std's `iterator.rs` now shows `pub const trait Iterator {` as the sticky header, `Iterator › next()` in the breadcrumbs and `next`'s ↓ marker. Before, the trait was missing from all of them.
  - **Checks:** fmt, all tests. Clippy has no new warnings (the two D-482 named remain).
- **Revisit:** when tree-sitter-rust reads this syntax itself, go back to the crate. The changes are worth offering upstream, as a PR from Chris's account if he wants.

### D-484 · Blame's labels slide in with its column; the author toggles blame (user)

- **What (Chris):** "When git blame is open, pressing the person's name again should close it. Also the fade in of the text should happen in concert with the slide, not before/after. And it should be part of the slide."
- **The labels:** fade on the column's own curve (`EASE_RESPOND` of its progress, D-475's fade over the last 55% gone) and are drawn from the column's moving edge (`annotation_text_x`: 8 px in, less what's still to open), so they come in from the left with it and go back out the same way.
- **The author's hint (D-481):** toggles blame in the editor clicked (`toggle_annotate_of`, whichever group it's in; it had only opened it, and in the main group's active file).
- **Found on the way:** resting the mouse on a hint row asked for the docs of the line under it (a `Debug` popup over the derive in the snapshot): a hint row isn't text, so it no longer starts hover docs or a ⌘-link.
- **Verified:**
  - **Tests:** the blame test: 30% open, the labels' opacity matches the column's openness, and they start at the moving edge. The hints test: resting on a hint row over text asks for no docs; it failed with the check turned off.
  - **Snapshots:** the author clicked once (blame open, the hint moved right with the text), then again where it moved to (closed).
  - **Checks:** fmt, clippy, all tests, `kit-spike` and `ui-spike --verify-partial` (0 differing pixels).

### D-485 · Blame's column eases out more: out-quint (user)

- **What (Chris):** "Can we choose an easing value that is more 'ease-out' esque" (for the blame column's slide and its labels, D-484).
- **Easing:** a new curve, `Easing::OutQuint`, `1 − (1 − t)⁵`: most of the way out in the first third, then a long settle. Out-cubic, the responses' curve, settles sooner. Its role is `EASE_REVEAL`, something opening out of an edge and closing back into it. The `BLAME` token (220 ms, unchanged) takes it in `CATALOGUE`, and the kitchen sink's Motion page lists it with its formula. Closing runs the same curve backwards (a fast start, slowing as it shuts), as it did with out-cubic.
- **Where:** the column's width and its labels' opacity, still one curve, so they stay together.
- **Verified:** the blame test (opacity matching the column's openness on the new curve); fmt, clippy, all tests.

## Open Phase 0 items

Summary, budgets against measurements, risks and a proposed Phase 1: [`PHASE0-REPORT.md`](PHASE0-REPORT.md).

- [x] Plugin ABI decision: WASM components + WIT on wasmtime (D-043)
- [x] Threading/snapshot model + salsa prototype (D-029 to D-033)
- [x] Durability for library inputs; revalidation cost measured and fixed (D-041, D-042)
- [x] Wire the three-tier model (D-033) into a UI spike: `editor-spike` (D-035 to D-037)
- [x] 100k-node virtualized tree with real scrolling and speed search (D-025, D-026)
- [x] IME plumbing (D-023) and AccessKit tree (D-024). Unit-tested.
- [x] Windowed `ui-spike --bench` at 120 Hz
- [ ] Live verification: Japanese/Pinyin input method, VoiceOver / Accessibility Inspector (needs Chris, or Accessibility permission for the terminal)
- [x] Framework-model ADR: AppKit-style retained widgets (ADR 0001, D-044)
- [x] `kit` core + basic widgets + dirty-rect redraw, pixel-verified (D-045, D-047)
- [ ] Energy measurement with powermetrics (needs sudo), then remove the full back-buffer copy (D-047)
- [x] Port the editor onto `kit` (D-049)
- [x] Blit scrolling (D-050)
- [x] Port the project tree onto `kit` (D-051)
- [x] Overlays/popups as `kit` layers + editor completion lookup (D-052)
- [x] Keymap + actions + responder chain (ADR 0002, D-054)
- [x] A scroll-view container (D-056)
- [x] The SwiftUI-style declarative layer (ADR 0003, D-058)
- [x] Caret blink with timed wakeups (D-040)
- [x] RGBA atlas for color emoji; atlas overflow handling (D-019)
- [x] Longer soak bench to explain sporadic dropped frames: compositor drawable waits, not CPU (D-060)
- [x] Tool-window slide during 120 Hz scrolling over 100k lines (PLAN §2.7): CPU p99 ~1.5 ms, 1–2 compositor drops / 30 s (D-060)
- [x] Flagship-language decision: Rust, as the first ecosystem mode (ADR 0004, D-062, user)
- [x] rust-analyzer (`ra_ap_ide`) in-process spike: fast (diagnostics ~1 ms warm, 5–10 ms after an edit), salsa shared, 3.5 GB on this repo (D-063)
- [x] rust-analyzer over LSP measured: as fast as in-process for editing (D-065, user)
- [x] LSP client as the editor's analysis backend in `editor-spike` (rust-analyzer on the Axum fixture) (D-068)
- [x] rust-analyzer memory on a typical project: ~1 GB (D-064, D-065)
- [x] Editor "lag" on horizontal caret/selection moves: a damage bug, fixed (D-067)
- [x] Ecosystem-mode system: languages and profiles (ADR 0006, D-144, user)
- [ ] Later (Chris, D-061): design system + public component API for plugins (an ADR)
- [x] Native menu bar from actions with muda (D-057, user)
- [ ] Windows + Linux runs. Windows `cargo check` passes; a Linux cross-check needs fontconfig (C) for parley's `fontique` (D-057)
- [ ] Skia and Vello versions of the same scene for comparison (D-016): proposed to drop (PHASE0-REPORT §7)
- [x] Text weight vs Core Text measured and matched on macOS (D-069)
- [ ] LCD subpixel AA + per-platform text matching on Windows/Linux (D-016, D-069): with the Windows port
- [ ] Variable fonts: apply variation coordinates when rasterizing, then consider the variable Inter (D-136)
