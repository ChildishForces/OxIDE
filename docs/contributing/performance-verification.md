# Performance and verification

This guide covers how OxIDE's work is measured and checked: the performance budgets and how to measure against them, the pixel-exact damage verifiers, headless snapshots and their scripted input, the tracing and bench tools, how tests must behave, live checks, and the measured results the project's choices rest on, including Phase 0's three spikes. The commands and environment variables are listed in `CLAUDE.md`'s Verification section; this guide gives the rules and lessons behind them. Rendering mechanics are in [`../rendering.md`](../rendering.md), the host's frame loop in [`../ui.md`](../ui.md), salsa and threading in [`../core.md`](../core.md). Phase 0's overall results are in [`../phase0-report.md`](../phase0-report.md), and the frame-streaming spike's in [`../remote-spike-report.md`](../remote-spike-report.md). Area-specific numbers live with their areas: the renderer's in [`rendering.md`](rendering.md), plugins' in [`plugins.md`](plugins.md).

## Measuring

### Practice

- **Measure before and after, and check the measurement itself.** A temporary counter once caught a row test counting the minimap column as touching every row. Keep the "before" build (for example in `/tmp`) to compare later, and put the numbers in the decision record and the pull request. (D-366, D-367)
- **Say what couldn't be measured.** Benchmarks run with the screen locked, or with windows in the background, present no frames and get no keyboard focus, so key-driven benches do nothing. Use the headless benches then (`ui-spike --bench-headless`, `GpuContext` without a surface), which measure CPU and CPU+GPU cost regardless of vsync and screen lock; windowed benches measure real pacing. Check for a locked screen with `ioreg -n Root -d1 -a | grep -A1 ScreenIsLocked`. (D-022, D-028, D-366, D-367)
- **Rebuild every binary after changing the host** (`cargo build --release --workspace`): stale spikes keep old host bugs (the occlusion spin was one). (D-046, D-066)
- **Text weight is measured, not tuned by eye:** `render-spike`'s `text-sample` against `tools/coretext-sample.js`, by total ink (see the rendering guide). (D-069)
- **Debug builds are about 11× slower, mostly OxIDE's own unoptimized code,** not its dependencies: resizing a long chat cost 19.54 ms of frame CPU in debug, 12.82 ms with dependencies at `opt-level = 2`, 2.65 ms with OxIDE's crates also at `opt-level = 1`, against 1.79 ms in release. Measure performance in release. (D-283, maintainer)

### Tools

- **`OXIDE_BENCH_ACTIONS=…` with `OXIDE_BENCH_SECS`** performs actions one per frame through the key path and prints frame stats with a per-phase profile (D-066, D-067). `scroll:24` in the list is a trackpad's precise scroll of 24 px through the event path, at the centre of the window with the keys, else the newest secondary window, else the main one (D-202, maintainer; D-1797340777); `resize:300` narrows and widens the window 1 px a frame through real layout, paint and present (`request_inner_size`, not AppKit's live-resize loop), the same window `scroll:` goes to (D-1797343534); `OXIDE_BENCH_DELAY=secs` waits before the first step (D-283, D-286).
- **`OXIDE_TRACE_STALLS=1`** reports stalls and input-to-present latency for presses only (releases draw nothing, and counting them made latency look like 85 to 500 ms). Accessibility updates are timed as possible stalls (D-066, D-067). It names the slow part: a frame's update or paint over 8 ms by phase, any workbench `will_draw` or `wake` step over 2 ms, any widget `draw` over 4 ms (by `Widget::type_name`), and the startup's steps in ms since `main` (D-203, D-206). For each window opened after the first it prints how long the app took to make it and to get its first frame on screen (D-580).
- **`OXIDE_TRACE_STEPS=1`** prints each `will_draw` and `wake` step's mean and worst time every 600 frames (all of `will_draw` is timed), for finding what a frame spends when nothing is slow enough to be a stall. It found a per-frame system call per terminal (0.082 ms) and per-frame `is_file` checks of open tabs (0.042 ms). (D-367)
- **`OXIDE_TRACE_FRAMES=1`** logs every frame step with timestamps; **`OXIDE_LOG_ACTIONS=1`** logs raw key events, keystrokes, menu choices and actions with whether they were handled. (D-057, D-066, D-067)
- **`editor-spike --bench-drag`** times drag selection headlessly (about 2 µs per event). **`editor-spike --bench-slide SECS`** scrolls a 100,062-line file at 1,200 px/s every frame while the Project tool window slides every 0.75 s; it excludes a 1.5 s launch warm-up, because the first quarter second has 60 to 180 ms gaps while the window activates and one run in three hits the 1 s `nextDrawable` timeout. (D-060, D-066)
- **Ignored benches** measure specific paths headlessly: `bench_resizing_a_long_chat` and `bench_streaming_a_long_reply` (Markdown layout in the agents' chat), `minimap_cost`, the shader preview's `bench_a_frame`. (D-147, D-283)

### What live traces found

- `OXIDE_TRACE_STALLS` on a live launch found a 280 ms first-frame stall (gutter markers worked out on the UI thread). A trace of thousands of 2 to 15 ms `run_tasks` wakes with no single long stall pointed to unmerged wakes. (D-358, D-360)
- **Work at launch or per wake that grows with the project** (walking folders, reading files) is a stall source; key it by what it depends on or move it off the UI thread (see the input and platform guide, and Swift tooling's poll in the languages guide). (D-360)

## Dropped frames

- **Steady-state dropped frames are compositor drawable waits,** not OxIDE's work: each is a 17 to 33 ms wait inside `get_current_texture` (`nextDrawable`) while that frame's CPU is under 2 ms. The slide soak showed 1 to 2 drops per 30 s (D-060), later 3 to 7 per 15 s with CPU p99 0.45 ms (D-114). Triple buffering didn't help (rendering guide). Revisit with `CAMetalLayer.displaySyncEnabled`, `CADisplayLink`-paced frames, or `maximumDrawableCount`. (D-060, D-114)
- The first frame after idle waits about 23 ms for a swapchain image (the display ramping up), and occasionally the display takes about 21 ms to hand over a drawable while in the background; both are outside the frame's work. (D-366, D-367)

## The pixel-exact damage verifiers

- **`--verify-partial`** (editor-spike, ui-spike, kit-spike) renders a full frame, interacts through the real event paths, re-renders only the damage (blits included) over the old frame and compares the result with a from-scratch render; any differing pixel is a bug. The first result: 0 differing pixels of 3.6 million, with damage covering 4.5% of the window. Each spike runs inside islands so the repair of island corners is always exercised. (D-047, D-049, D-050, D-051, D-108)
- **Only the verifiers can show damage bugs:** headless snapshots draw everything. (D-096)
- **Steps include the smallest moves** (one character, one row, one pixel), not just big jumps. A damage bug that repainted nothing for in-line caret moves hid for weeks because other damage (the status bar's `line:col`) made every frame look right. (D-067)
- **Steps drive input as a user would** (clicks, actions), never model methods such as `buffer.set_caret` that skip the widget's damage. Edit steps re-parse as the workbench does, and a step that tests damage without a re-parse must not re-parse, since a re-parse's repaint hides bugs. (D-077, D-096, D-147)
- **Scrolling with animations paints every frame of the momentum,** not a jump to the animation's end, or bugs that accumulate per frame hide. (D-225)
- **Verifiers run with animations instant** (`focus::set_instant`). Steps that must scroll both axes use mouse-wheel deltas, since fast trackpad steps would be one gesture locked to one axis. (D-366, D-429)
- **New drawing gets new steps.** Examples: a surface view (added, one pixel changed, dimmed; D-333); the table, 14 steps (scrolling 1 px down and across, 37 and 53 px, diagonally, selecting and editing, sorting; D-386); in editor-spike, a bookmark mnemonic (D-905), related-place marks (marked, one left, gone; D-940), the floating Load Changes button (D-946, corrected by D-957), a changed debug value (D-957), the scrollbar lens (shown, 1 px down, 40 px down, a scroll under it, off; D-970) and line-highlighter coloring (D-1026), all at 0 differing pixels. The problems widget's fixed-over-scroll drawing passes with problems on screen from step 25 (D-590).
- **Anything fixed over scrolled content must be repainted after a blit** (copy buttons, fades, hairlines): `kit-spike --verify-partial` caught a copy button not repainted after a sideways blit. (D-359, D-433)
- **A band a blit leaves out must not have scrolled content drawn in it either,** or the content's slivers stay there stale: a `TreeView` with a top hairline leaves its inset out of blits, so its rows aren't drawn in the inset (the Agent Sessions list's own 3 px, with nothing over it, ghosted). (D-1797344936)
- **A verifier's scroll steps are each a gesture of their own** (`WidgetTree::new_scroll_gesture`): steps come faster than fingers, so a sideways step locked the next vertical ones to the x axis, and editor-spike's hairline steps scrolled nothing for a long stretch. A step that repaints 0 rects is a sign it didn't happen. (D-1797344936)
- **The workbench has no pixel-exact verifier of its own;** damage culling there rests on the kit's and the editor's. (D-366)
- **Check a run for panics too, not only for differing pixels.** D-946's editor-spike steps typed a line under the floating button and deleted it, leaving the caret where a later step's direct `set_caret` repainted nothing, and that step panicked unseen. Steps near fixed overlays now scroll under them (1 px down, a row back, 20 px down), and the whole run passes with 0 differing pixels and no panic. (D-957)
- **When a step fails, first check the verifier reached the state it meant to test.** Editor-spike's "`*/` recolours the rows below it" step failed for a long stretch (D-333, D-339, D-344, D-382, D-404, D-407, D-468, D-475, D-481, D-486, D-493 all recorded it, and it failed the same at older commits): the verifier clicked past the visible rows, since the only function in view was on the last line (D-382 found the click missed). It now picks a function with room below, else types `*/` right after `/*`. After the fix all 334 of editor-spike's steps matched a full redraw (sticky headers in 5 of 7 steps), kit-spike's 60 and ui-spike's 19 too. (D-589, D-584, D-577)
- **Diagnosing failures:** `OXIDE_VERIFY_PNG_DIR=dir` saves each step's frame and its reference (`-ref.png`, `kit-NN-ref.png`; ui-spike too, D-248), and `OXIDE_VERIFY_DAMAGE=1` prints each step's damage rects (kit-spike, editor-spike). Compare against the reference frames. (D-055, D-059, D-077, D-081, D-187)
- **Known noise:** with `OXIDE_VERIFY_PNG_DIR` (slower steps) a blinking caret can differ between partial and full renders. An intermittent 113 or 128-pixel difference in two editor-spike steps was seen once and not reproduced (revisit: find its source) (D-101, D-138). An intermittent 6 px column of differing pixels at the window's right edge (x 1192 to 1198, outside the damage) appeared in about one in three `kit-spike` runs in its table steps (D-693).
- **Key routing can't be pixel-verified** (winit's `KeyEvent` can't be constructed): test it with unit tests, using probe widgets and `perform_action`. (D-053, D-054)

### The layout check

- **`OXIDE_VERIFY_LAYOUT=1`** lays everything out again from nothing after each incremental layout and prints any mismatch; `=panic` panics. Run the tests with `=panic` after touching layout or a widget's `measure` (tool window modes, editor windows, tab layouts and hairlines all did). (D-366, D-917, D-965, D-966, D-1041)

## Headless snapshots

### What they do

- **`--snapshot out.png` renders headlessly.** `OXIDE_SNAPSHOT_WAIT=secs` runs frames (paint included, since the workbench does its work in `will_draw`) and wakes first, so language server results show. Snapshots don't read or write the remembered workspace state unless `OXIDE_STATE_DIR` gives them a state folder of their own, and without it they put caches in a temporary folder of the run's own (`state::cache_dir`), never the data folder. (D-017, D-078, D-081, D-105, D-145, D-146, D-180, D-728)
- **Secondary windows** are rendered too, each to its own PNG and blended over the main image (premultiplied); typed text and clicks inside one go to it, and they are painted on every loop iteration so clicks land on laid-out widgets. (D-197, D-198, D-199)
- **`OXIDE_SNAPSHOT_SIZE=WxH`** sets a project window's size (the documentation's screenshots use 1200x760; D-1045). **`OXIDE_SNAPSHOT_SCALE=2`** draws at that scale whatever the screen's; only drawing changes, so OS sizes and positions (the pointer, overlay frames, split sizes) are still read at the screen's scale and scripted clicks land where they did at 1×. Rejected: opening snapshot windows on the densest screen (winit reports no monitors to a hidden app) and Zoom IDE at 200% (`OXIDE_SNAPSHOT_SIZE` isn't zoomed). (D-1045, D-1064)
- **`OXIDE_SNAPSHOT_FRAMES=dir`** saves the first window's frames during the wait (secondary windows drawn over it), from when the input starts or `OXIDE_SNAPSHOT_FRAMES_FROM` seconds in, `OXIDE_SNAPSHOT_FPS` a second (default 30). Frames are read back on the UI thread and written as fast-compressed PNGs by four workers; `frames.txt` gives each frame's time so playback is real-speed. Measured: 30 fps at 2× (2400×1520), 211 frames in 7 s. (D-1064)
- **Other switches for headless checks:** `OXIDE_START_ACTIONS=ide.findInPath` performs actions once in a live window, for checks without clicking (D-197, D-198, D-199); `OXIDE_OPEN_URLS_TO=file` makes `oxide_ui::open_url` write each URL to a file instead of opening the browser, which confirmed External Documentation's URLs (`doc.rust-lang.org/stable/std/...HashMap.html`, `docs.rs/uuid/...`) and that unused code fades after save (D-605); `OXIDE_PREVIEW_FRAMES=1` forces live previews to send frames instead of layers (headless snapshots always use frames; D-341, D-347); `OXIDE_VOICE_WAV=file.wav` plays a WAV as the microphone for voice input (D-1798490788); `OXIDE_BSP_LOG` logs sourcekit-lsp's requests to OxIDE's build server (D-347); `OXIDE_OVERLAY_WINDOWS=0|1` puts overlays in windows of their own (D-427); `OXIDE_PR_PAGE=file.json` renders a pull request page from a saved GraphQL answer, so snapshots need no GitHub account, and `OXIDE_WEB_IMAGES=1` turns web images (avatars, comment images) on in tests and snapshots, where they're off by default (D-1148, maintainer).

### Scripted input

- **`OXIDE_SNAPSHOT_INPUT`** drives a snapshot: menu actions, typed text, `wait:ms`, `click:x,y`, `rclick:x,y`, `move:x,y` (logical px), `press:x,y` and `release:x,y` for a drag's halves with `move` between (D-344, D-364, D-1062), `scroll:x,y,dy` for a trackpad's precise scroll (D-372), `blur` and `focus` for the window going to the background and back (D-249), and `key:cmd+k` for a key pressed through the keymap, two-stroke shortcuts included (`View::remote_key`; D-901). (D-078, D-081, D-145, D-146, D-180)
- **Scripts start halfway through `OXIDE_SNAPSHOT_WAIT`, and steps past its end are dropped silently.** A click that seems not to land may have run out of time: with a sync and a language server starting, 14 s wasn't enough for a dozen steps. Give scripts enough wait, and with a long leading wait work it out, as `tools/docs-screenshots` does. (D-279, D-563, D-640, D-641, D-651, D-1045)
- **`click:x,y` uses the main window's logical coordinates;** a secondary window (Settings, centered at 210, 90 in a 1400×900 window) is hit by its frame there. (D-822)
- **When checking by crop or click position,** account for code vision's hint rows above lines, which arrive at different times and move the lines; place the caret by keystrokes. Read pixels from the PNGs to check colors and sizes, sampling the right columns. (D-401, D-402, D-434, D-438, D-496, D-517)
- **What snapshots can't do; cover these with tests using real widget-tree clicks:**
  - headless runs perform actions directly, so they can't catch gaps between a keystroke and its action (an unnamed F7 was one); key paths still need live checks with real keys (D-100);
  - send phased gestures, wheel notches or pinches; press and drag reliably on some widgets; hold a modifier (⌘-click); type in steps finer than a whole string (wrap-while-typing can't be driven) (D-344, D-540, D-542, D-555, D-640, D-641, D-651);
  - open the gutter ▶'s Run menu by click, choose rows in submenus, or open a context menu's submenu; in some dialogs a second scripted click is lost (D-382, D-385, D-393, D-944, D-947);
  - draw the preview pane's pop-ups or native layers; send input into the Documentation window; reach the chat's tree with `scroll:` steps; switch themes (D-381, D-385, D-468, D-469, D-475, D-1043, D-1045). The Settings window is drawn and takes typed text (the `settings` and `settings-search` screenshots, D-782, D-1045), but a click reaches it only when aimed in the main window's coordinates (Settings sits at 210, 90 in a 1400×900 window) and within the wait (D-822), and clicks on some of its controls still miss (D-902, D-1143);
  - show an animation's frames rather than where it ends (frames about 40 ms apart at best, so a 150 ms fade can't be caught reliably); test animations directly (D-429, D-435, D-555).

## Tests

- **Write a test that fails without the fix,** and test interactions through the tree as a user makes them (a double-click with a 1 px twitch and release). Examples: the tab drag slot sweep, the table scrollbar grab, the tree's details scroll, the tab reveal sums. Reproduce a layout bug with a test first: a sweep of fractional widths (200 to 420 px in 0.3 px steps, 0.7 px offset) found the `DocPopup` clipping before the fix. (D-368, D-369, D-411, D-413, D-441, D-442, D-468)
- **Tests that depend on a constant derive from it** (half of `DURATION`, not a literal). (D-415)
- **Tests don't depend on process-global state another test may set.** `syntax_theme`'s tests read the process's global theme and passed only when another test had switched to Light first; they now name their theme. Likewise check what a value resolves to, not its stored spelling (a `cwd` saved as `""` resolves to `$PROJECT_DIR$`). (D-1099, maintainer)
- **Tests of background cleanup wait for every effect they check.** `agents::tests::a_session_in_a_worktree` was flaky because it waited only for the worktree folder to go while removal continued off the UI thread (`worktree prune`, then `branch -D`). (D-306)
- **While any test is known to fail, run `cargo test --workspace --no-fail-fast`:** plain `cargo test --workspace` stops at the first failing test binary and hides later ones (the profile boundary test once went unrun behind a flaky workbench test). (D-281, D-306)
- **Tests in platform crates don't name agents or tools either;** use generic stand-ins such as "Stand-in". (D-277)
- **Known flaky:** D-653's `partial_commits_leave_out_whats_unticked` once failed its `git status` check in a full workspace run (it passes alone and in full workbench runs); a timing race, left as it is. (D-662)
- **Measure per-keystroke language hooks on long documents:** Markdown's keys at 100,001 lines went from 34 ms for any key to 2.5 µs for a letter and 0.57 ms for Enter in a list item (`keys_are_cheap_in_long_documents`). (D-682)
- **Ported test suites can play the language server:** intellij-rust's Change Signature and Move suites run on a harness that answers usages and implementations by name (`#[cfg(not(intellij_rust))]` inactive), without rust-analyzer. (D-610, D-611, D-612)

### Leave the user's machine alone

- **Tests never write the user's data folder, `HOME` or shell history.** Asking for a path makes nothing (`state::scratches_path`, not `scratches_dir`, which creates the folder); the workbench's `data_dir` is a temporary folder under its tests; forgetting a never-answered consent writes nothing; `oxide-terminal`'s tests run shells with a scratch `HOME`, `ZDOTDIR` and `HISTFILE` (they had appended to `~/.zsh_history`); plugin tests compile with `extensions_cached_in(.., None)`. `run::tests::tests_leave_the_data_folder_alone` reruns its test binary under a scratch `HOME` and asserts it stays empty. (D-380, D-839)
- **Any manual run of the binary needs a scratch `OXIDE_STATE_DIR`:** a stray `--help` run from a fixture copy's folder opened the fixture with the real state, adding it to `recent.json` and making its state folder. (D-857)
- **A test's temporary folder has `std::process::id()` in its name,** and a counter or the thread's id if the process makes several. nextest runs each test in a process of its own, where thread ids repeat, and macOS's clock ticks in microseconds, so neither alone keeps tests running at once apart.
- **Checks of features that read the user's configuration point `HOME` and `OXIDE_STATE_DIR` at a scratch folder:** import checks use a temporary VS Code `User` folder; signing checks a throwaway key; GitHub and GitLab flows run against a local stand-in and a bare repository; tools installed for checks (evcxr, cargo-generate) go into a scratch `--root`, not `~/.cargo`. (D-903, D-913, D-942, D-997, D-1004, D-1008)
- Tests that would use the real Trash (Overwrite in a file move) aren't run; tests use a per-thread clipboard stand-in, not the real clipboard. (D-647, D-649)

## Live checks

- **Live checks on the maintainer's screen** (real clicks, `screencapture`, live traces) need the maintainer's OK; otherwise leave them as not verified and say so. (D-350, D-351, D-358, D-427)
- **Language servers are verified live in temporary projects with installs local to them** (for example `env -i HOME=<empty> PATH=/usr/bin:/bin` to prove no `node` is needed); servers not installed, or not allowed to be fetched, are reported as not run. (D-371, D-408, D-424)
- **Network-dependent installs are tested by ignored tests run by hand** into throwaway folders (`components_install_from_their_sources`, `bundles_install_from_their_sources` with `OXIDE_TEST_ROOT`), with package managers' caches redirected there too, and deleted after. Measured: Go 1.27.4 from go.dev in 5 s, gopls 11 s, Delve 4 s, uv 2 s, esbonio 1 s, ruby-lsp 1 s. (D-570, D-575)
- **Live checks of tool-backed features use a target folder of the run's own.** S13's inspections were checked with headless release runs on a copy of `fixtures/axum-service` with its own `CARGO_TARGET_DIR` and state folder: yellow waves and scrollbar marks for three warnings, ⌥⏎'s submenu, Suppress for statement writing `#[allow(clippy::len_zero)]`, Inspect Code finding 3 problems, Silent Code Cleanup removing two `mut`s through rust-analyzer's fixes. With a shared `CARGO_TARGET_DIR` one run found only 2 of 3 (Clippy's result missing after the save-triggered check). (D-714, D-719)
- **Verify "nothing runs" by counting every child process, not one known server.** D-750's live check counted only rust-analyzer and missed `cargo metadata`. The method: a project whose `rust-toolchain.toml` sets `[toolchain] path = …/tc` with stub `cargo`, `rustc`, `rustup`, `rustfmt` and `rust-analyzer` that log their command line and fail; a `.git/config` with `core.fsmonitor` and a `filter.evil.process` that log; a README with a `sh` block and a `file:` link to a logging `.command`; a release build, `RUSTUP_TOOLCHAIN` unset (as in a Finder launch), scratch state, `OXIDE_SNAPSHOT_TRUST=ask`. Untrusted, every log stayed empty. Trusted, `cargo --version`, `cargo metadata`, `cargo metadata --no-deps`, `rustc -vV`, the git filter and the Markdown command ran. A spoofed worktree opened untrusted; a real `git worktree add` worktree opened trusted. (D-764, D-750, D-757)
- **Accessibility without VoiceOver speaking:** read macOS's Accessibility API from a small Swift program (no keys sent), with `OXIDE_START_ACTIONS` to put the focus somewhere; trust the scratch project first, or the trust prompt takes the action. (D-915, D-916)
- **Private-API work (preview hosts, simulators) is checked in a harness:** the real host shown through a `CALayerHost` in an off-screen window and captured with ScreenCaptureKit, counting blank frames and latency. A click showed in about 15 ms at about 64 fps; under a 120 Hz flood of mouse moves clicks took about 40 ms while the host measured the view per move. (D-348, D-349)
- **`fixtures/viewers/`** is the fixture for every viewer and the shader preview. (D-538)

## Spike 1 results

The renderer (2026-11-20; M4 Max, 2880×1800 @ 2×, 120 Hz; `render-spike`). Scenario: a 100k-line file, plus a 260 px project-tree tool window, gutter, current-line highlight, status bar, and a popup with a blurred shadow. In `--bench 10` the tool window and popup toggle every 0.75 s. The first half scrolls steadily at 3,000 px/s; the second jumps randomly every frame, so every visible line misses the shaping cache.

| Metric | Steady scroll | Random jumps |
|---|---|---|
| Present interval p50 / p99 | 8.33 / 9.69 ms | 8.33 / 9.12 ms |
| CPU (build scene + encode) p50 / p99 / max | 0.45 / 2.41 / 2.93 ms | 2.22 / 3.05 / 3.32 ms |
| Frames over 1.5× refresh | 3 / 579 | 0 / 579 |

- The budget at 120 Hz is 8.33 ms; worst-case CPU uses about 40% of it.
- The 3 drops (max interval 33 ms) didn't coincide with CPU spikes (CPU max 2.9 ms); three earlier runs had none. The cause is the compositor's drawable waits (see Dropped frames).
- Idle: 0.0% CPU, about 106 MB RSS. Process start to first frame written: 0.23 s, GPU setup and system font discovery included. Atlas: 380 rasterized glyphs, 3.4% occupied.
- Conclusion: the custom wgpu renderer (wgpu, parley and swash; no Skia or Vello) clears Phase 0's performance targets by a wide margin. (D-008)

## Spike 2 results

The UI (2026-11-20; M4 Max, headless 2560×1800 @ 2×; `ui-spike --bench-headless`). The project tree is the real cargo registry source: 108,615 nodes, fully expanded.

| Metric | Result |
|---|---|
| Scan the filesystem | ~340 ms |
| Expand all (108,615 rows) / collapse all | 0.4 ms / 0.01 ms |
| Scroll 50 px/frame, 700 frames: CPU paint + encode, p50 / p99 / max | 0.05 / 0.14 / 0.26 ms |
| Same, CPU + GPU, p50 / p99 / max | 0.21 / 0.76 / 2.6 ms |
| Speed-search keystroke, with a match / matching nothing (full scan) | ~0.00 / 1.5 ms (2.3 ms worst) |
| Next/previous match | < 0.01 ms |

Windowed (`ui-spike --bench`, 120 Hz):

| Metric | Result |
|---|---|
| Scroll, 6 s | interval p50 8.33 / p99 9.55 ms; CPU p50 0.63 / p99 1.47 / max 2.05 ms |
| Frames over 1.5× refresh | 2 / 703 |
| No-match keystroke | 3.5 ms mean, 6.1 ms max |

- The 2 drops (33 ms) coincided with idle CPU, the same signature as spike 1's. A re-run of `render-spike --bench 10` had 0 drops in 1,161 frames.
- A no-match keystroke costs more windowed than headless (probably CPU frequency or cache effects while the window is active); it still fits in a frame, and was the first candidate to move off the UI thread.
- Pending at the time: a live accessibility check (System Events needs Accessibility permission for the terminal), and a real input method and VoiceOver, which need a person at the keyboard. (D-025, D-026)

## Spike 3 results

Analysis on salsa (2026-11-20; M4 Max, 16 threads; `core-spike`). The workspace: 2,000 generated files, 1.31M lines, 56 MB, about 51k distinct names, 3,871 unresolved-call diagnostics.

| Scenario | Result |
|---|---|
| Cold analysis, 1 thread / 16 threads | 138 ms / 87 ms |
| Memory after full analysis | 199 MB RSS (+78 MB for memoized results) |
| Warm re-query, no change | 0.02 ms |
| Body edit: set / open-file diagnostics / whole workspace | 0.012 ms / 0.28 ms / 15.3 ms (1 parse and 1 diagnostics executed; the rest is revalidation, D-034) |
| Rename (19 caller files): set / whole workspace | 0.057 ms / 27.4 ms (index rebuilt, all resolves re-run, only the 19 callers' diagnostics re-executed) |

Typing simulation: 240 edits at 120 Hz, every 30th renaming a symbol.

| Background worker | Edit blocks, p50 / p99 / max | Open-file diagnostics, p50 / p99 | Workspace fresh after last key |
|---|---|---|---|
| None | 0.022 / 1.8 / 2.0 ms | 0.54 / 10.2 ms | n/a |
| Sequential | 0.065 / 1.3 / 1.8 ms | 0.20 / 3.7 ms | 22 ms |
| Parallel (rayon, D-032 fix) | 0.199 / 1.8 / 2.2 ms | 0.22 / 4.4 ms | 18 ms |
| Parallel, before the D-032 fix | 11.7 / 14.1 / 23.1 ms | 0.19 / 4.0 ms | 19 ms |

- salsa delivers what IntelliJ's caches do, with exact invalidation.
- The snapshot and cancellation model keeps write latency low once long loops check for cancellation (D-032).
- Tail latencies of a few ms argue for keeping salsa off the UI thread entirely (D-033). The rules that follow are in the core guide and `core.md`.

## Other measured results

### Idle, input and startup

- **A blinking caret costs about 0.7% CPU** though it repaints only about 0.9% of the window: fixed overhead dominates (the wake, acquiring a drawable, a full 14.6 MB back-buffer copy, present, the compositor). Next steps recorded then: measure energy with `powermetrics`; remove the full copy (a layer that keeps its contents) or blink the caret in a layer of its own.(D-047) The second was done: at rest the caret is the compositor's and there are no frames, which took the process from 774 to 322 MB (ADR 0030, D-1798675579).
- **Input lag:** one action per frame in editor-spike costs frame CPU p99 1.3 to 2.0 ms; real key presses reach the screen in p50 0.9 ms, p99 5.8 ms; drag selection costs about 2 µs per event. A reported lag turned out to be a damage bug (D-067). (D-066)
- **After milestone 1:** real app actions cost frame CPU p99 0.56 to 0.79 ms; the workbench's `will_draw` mean 0.05 ms; idle 0.30%; headless startup to first frame 0.23 to 0.28 s (a shown window adds about 0.25 s of activation), within the 1 s budget. (D-114)
- **Startup:** grammars' queries compile on a `grammars` thread as soon as the workbench creates `Syntax` (about 100 ms before the window exists; Rust's take 12.3 ms, Markdown's 2.7 ms); the `TextSystem` (26 ms, mostly font discovery) is built on a `fonts` thread from the host's start, so the renderer is ready 2 to 3 ms after the GPU instead of 28 ms; in the first second after showing the window the host retries an occluded window every 8 ms, not 100 ms. First frame on screen went from 261–348 ms to 237–251 ms (5 runs each). Most of what's left is macOS: about 85 to 100 ms launching before the event loop and about 80 ms before a new window counts as visible. Showing the window before GPU setup was tried and reverted (showing costs about 30 ms, and the first frame landed no sooner). (D-206)
- **One app, many windows (ADR 0022), measured live** on temporary copies of `axum-service` and `swift-package`: a second project in the running app took 6 ms to make and was on screen 66 ms after the request; as its own process (`--new-instance`) its first frame came 198 ms after `main` began, plus process launch. Resident memory: one project 213 MB; a second in the same app 225 MB (+12 MB); the second as its own process 210 MB. Idle CPU with two windows settled: 0.0% (`top`, 5 s samples). A second project costs about a third of the time and a seventeenth of the memory, with no idle cost, so ADR 0022's choice holds. (D-580)

### Frames: scrolling, editing, large files

- **Before damage culling** (live windows; a temporary copy of `fixtures/axum-service` plus a 12,431-line file; `OXIDE_BENCH_ACTIONS`, then `sample`): scrolling 24 px a frame, 0 dropped, frame CPU mean 1.06 ms, p99 2.67 (paint 0.73); caret moves mean 2.0 ms, p99 3.9 (layout 0.5, paint 0.87); newline and delete mean 0.85 ms; the main thread about 85% waiting for vsync. A third of the editor's paint was the minimap reading and hashing its ~240 lines on every repaint. (D-366)
- **After culling:** rows highlighted over a 3 s scroll 6,433 → 1,400; scroll paint 1.69–1.82 → 1.12–1.13 ms with the screen locked (interleaved runs), and live 1.17 → 0.84 ms, frame CPU mean 2.05 → 1.81 ms, p99 3.50 → 3.01. Walking sticky headers down instead of up: frame CPU 1.81 → 1.30 ms, paint 0.84 → 0.57 ms. Instance upload after culling is small (7 of about 125 samples, mostly the minimap, which repaints whole on each scroll frame). Caret-move and layout gains weren't measured (bench windows opened without keyboard focus). (D-366, D-367)
- **Minimap:** 0.26 ms against 0.14 ms per frame scrolling 100k lines (`minimap_cost`). Git's read costs are in the version control guide. (D-147, D-157)
- **Theme tokens cost nothing measurable:** `ui-spike --bench-headless` scroll p50 0.71 to 0.72 ms before and after. (D-339)
- **Typing in a 203,875-line Rust file** (`OXIDE_BENCH_ACTIONS=insertNewline,deleteBackward`, no language server) went from 59.8/75.9 ms CPU per frame (mean/p99), 35.7 ms per keystroke, 159 of 159 frames dropped, to 0.87/1.02 ms, 0.04 ms, 4 of 2,401 dropped. Left then: applying the runnables of a file with about 2,000 tests costs about 8 ms when typing pauses; first frame 46 ms, first parse landing 11 ms. The rules are in the editor and languages guides. (D-205, maintainer)
- **Scrolling large files at 1× with the minimap on:** a 200,000-line Rust file, Page Down 2.0/2.4 ms CPU per frame (mean/p99), `scroll:24` 1.0/1.3 ms; 20,000 lines of about 1,500 characters (30 MB) 1.8/2.5 ms; all holding 120 Hz. (D-202, maintainer)
- **Work that isn't the file's:** scrolling a 794-line file with nothing else changing laid the whole window out every frame (the Debug window's tabs, with no session) and worked out the file's type for every menu item. Without either: frame CPU mean 1.47–1.59 → 0.94–1.00 ms, layout 0.3 → 0 ms. `WidgetTree::needs_layout` lets a test check that a sync with nothing new asks for no layout. (D-1798649552)
- **Inlay hints looked up by line:** scrolling `index.rs` in a 7680×2120 window went from 3.52/4.40 ms CPU per frame to 2.01/3.43 ms, scene building 3.24 → 1.57 ms, editor draws over 4 ms from 52 to 6 a minute. The maintainer's reported lag wasn't reproduced (not tried: a real trackpad's stream, a full-size Retina window). (D-204)
- **A large CSV** (100 MB, 3.2M rows, release, M-series): a cell edit 2.5 ms, the worst of 20 (it was a whole write, 487 ms for 1.9M rows); the frame starting the read 8 ms, and the read 310 ms on a worker (it was on the UI thread); opening the text in the editor 577 ms (unchanged). (D-1036)

### Chat and Markdown

- **Resizing a long chat** (14 long replies, M-series, 2×, `resize:` bench): release 1.79/3.09 ms frame CPU (mean/p99), layout 1.34 ms, 8 of 1,657 frames dropped; debug 19.54/30.77 ms, 271 of 273 dropped (see the debug-build note above). (D-283, maintainer)
- **After stable wraps and reusing tables and lines** (D-286, rendering guide): headless layout per 1 px step 1.36/3.50 → 0.38/1.98 ms (median/p95); live resize in release 1.79/3.09 → 1.24/2.29 ms; in debug 19.54/30.77 → 1.66/2.99 ms with 6 of 1,668 dropped. Revisit: lay out only messages near the viewport if long sessions still resize slowly. (D-286, maintainer)
- **Streaming a reply** of 7,466 characters in 40-character chunks cost 0.34 → 2.32 ms a chunk, since the whole message was re-parsed and re-shaped each chunk (total cost growing with the square of the reply); a fix wasn't done then. (D-283)

### Features

- Whisper tiny.en transcribes a 3.7 s sentence in 0.40 s (release, CPU, M-series). (D-939)
- Harper grammar checking: 228 crates; a workbench rebuild 117 s wall, 1,094 s CPU; release binary +12 MB. (D-988)
- Spelling dictionaries for Vietnamese, Indonesian and German (929,602 words expanded) downloaded and loaded in 2.7 s. (D-989)
- TeX math: about 0.4 ms a formula. (D-1014)
- `oxide docs export`: 66 pages, 0.9 MB of JSON, 2.2 s. The documentation's screenshots: 60 pictures in 3 min 38 s, 9.9 MB. (D-1044, D-1045)

### Measured elsewhere

These numbers are recorded with their areas' rules: Java through headless IntelliJ against JDT LS (first diagnostics, completion, memory; D-461); kotlin-lsp's memory with a 1 GB heap (D-463); hierarchy markers' question counts, 67 against 603 (D-491); eager query compile times (D-512); the shader preview's frame cost, 1.02 ms median at 1600×1200 (D-553), and its live pacing, 8.32 ms median at 120 Hz (D-558); area-averaged image shrinking (D-541); the patched tree-sitter-rust's error counts and parse times (D-483); MSBuild evaluation about 130 ms a project (D-459), Gradle's model 0.35 s (D-464), Maven's effective POM 0.7 s (D-465); the Java server's reconcile, 30 to 60 ms (D-478).

## The frame-streaming spike (ADR 0023, option A2)

- **`spikes/remote-spike`** (with `oxide_render::remote`, `oxide_ui::remote`, the host's serve mode `OXIDE_SERVE=addr`, and `View::remote_key`) ran OxIDE headless in a Linux arm64 container (Debian bookworm, Xvfb, Mesa's software Vulkan), with a Mac window drawing its frames and sending input over TCP through OrbStack's port forward on the same Mac. Scenario: axum-service with rust-analyzer, Go to File, 22 typed characters, opening `Cargo.lock`, 120 scroll steps of 24 px each way, idle. The full report is [`../remote-spike-report.md`](../remote-spike-report.md). (D-893)
  - Linux server: input to frame arrival for keys median 2.5 ms (p95 4.2, worst 9.9), scrolls median 1.0 ms (p95 1.5), menu actions about 8.5 ms; server paint median 0.7 ms a frame; frames median 39 KB for a key (9.6 KB with LZ4), 90 KB for a scroll step (10 KB with LZ4), 1.8 KB for the server's own frames; 753 frames in 78 s, 29 MB; LZ4 costs 0.1 ms a frame and shrinks 4 to 9×. Idle about 0.4% CPU, 200 MB resident; binary 151 MB stripped (46 MB gzipped).
  - Mac server: keys 1.7 ms, scrolls 1.0 ms, 37 KB a frame.
  - A scroll's damage is about 12% of the window, but the minimap redraws whole (about 900 of 980 quads; quads are 64 bytes and repetitive).
  - Not measured: a real network (20 to 50 ms per key over SSH, where option B types locally), a live client (screen locked), secondary windows, menus, the clipboard, dialogs, IME, the terminal's raw keys, accessibility.
  - Reading: for a local container, streaming adds 2 to 3 ms a keystroke and under 1 MB/s with LZ4 while scrolling; SSH is where it would hurt.
- **Linux facts from the spike:** the app builds for Linux unchanged (2 min 55 s cold on 16 cores) and renders correctly under Xvfb with `libxkbcommon-x11` and a Vulkan driver. **File watchers must ignore access events:** Linux inotify reports reads, so the settings watcher (which also watches the themes folder) reapplied the theme every frame at 21% CPU; access events are now ignored, as `watch.rs` and `scratches.rs` already did. A production remote backend needs a no-display mode (`Cx` holds a winit window). (D-893)

## Superseded and historical decisions

- D-066: the lag report's open question; the cause was a damage bug (D-067). Its tooling (`OXIDE_BENCH_ACTIONS`, `OXIDE_TRACE_STALLS`, `--bench-drag`) and measurements are kept above.
- D-714: S13's inspections checked live; its lessons are under Live checks.
- D-857: the terminal review fixes' checks (clippy, tests, `--verify-partial` at 0 differing pixels, headless snapshots); its lesson (a scratch `OXIDE_STATE_DIR` for any manual run) is under Tests.
- D-333, D-339, D-344, D-382, D-404, D-407, D-468, D-475, D-481, D-486, D-493: recorded editor-spike's failing "`*/` recolours the rows below it" step, an older break of the verifier's own setup fixed by D-589.
