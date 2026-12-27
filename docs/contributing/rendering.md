# Rendering

This guide covers `oxide-render`: the GPU setup, the scene and its primitives, color and blending, text shaping and rasterization, fonts, the glyph atlases, icons and SVG images, externally produced surfaces, the shader preview renderer and image scaling. How the renderer works step by step is in [`../rendering.md`](../rendering.md) (its §9 is the recipe for a new primitive); the host and frame loop that drive it are in [`../ui.md`](../ui.md). Themes, which decide every color the renderer is given, are [ADR 0017](../adr/0017-themes.md). Damage, culling and blits as the widget tree uses them are in the UI framework guide ([`ui-framework.md`](ui-framework.md)); how to measure and verify rendering work is in [`performance-verification.md`](performance-verification.md), whose "Spike 1 results" are the renderer's founding measurements.

## GPU setup

- **wgpu, FIFO present, frame latency 2, high-performance adapter.** FIFO (vsync) is the only present mode available everywhere and gives true 120 Hz on ProMotion displays. Triple buffering (latency 3) was measured and rejected: it dropped no fewer frames in 30 s slide soaks (2, 0, 2 against 2, 1, 1) and added one frame of input latency. (D-007, D-060)
- wgpu 30's API, for orientation: `Queue::present(SurfaceTexture)`, `get_current_texture()` returns a `CurrentSurfaceTexture`, and pipeline layouts are slices of `Option<_>`. (D-007)
- **`GpuContext::new` takes an optional surface**, so headless benchmarks render offscreen and measure CPU and CPU+GPU cost regardless of vsync, window visibility or a locked screen. (D-028)
- **`Renderer::snapshot` renders one frame offscreen and reads it back** to a PNG (`--snapshot out.png`): no screen-recording permission is needed, and it is the base of golden-image tests and every headless check. (D-017)

## The scene and its primitives

### Layers, quads and sprites

- **Two primitives: instanced SDF quads and atlas glyph sprites**, in back-to-front scene layers. Each layer costs at most three draw calls (quads, mask glyphs, color glyphs). Popups and overlays go in a new layer so they paint over everything before them. (D-008, D-019)
- `Quad` evaluates a rounded-box SDF, so corners and borders are anti-aliased. Sprites are pixel-snapped and read the atlas with `textureLoad` (no filtering). (D-008)
- **Within a layer, shapes paint under text.** Anything that must cover text (a copy button over code, an opaque header over rows) needs its own layer: `Scene::push_layer`. (D-359)
- **Each instance carries its own clip rect**, tested in the fragment shader, so clipping never breaks batching and nested clips are intersections. Revisit if clip discards show up in GPU profiles. (D-008)
- **Bordered quads premultiply the border and fill colors before mixing,** then apply coverage. Mixing straight colors blended toward a transparent fill's black and gave island corners a dark fringe. (D-132)
- **Hairlines are never thinner than a device pixel.** `Scene::quad` draws a plain fill thinner than a device pixel as one device pixel, on the whole pixel its center falls in, and a border thinner than one as one device pixel. Rounded and blurred quads keep their size, and layout is unchanged; only what is drawn becomes a whole pixel. Otherwise a 1 px line at scale 0.8 blends faintly across two pixels and can vanish. (D-1054, maintainer)
- Smaller scene API pieces: `Scene::set_origin` paints a subtree at another origin (overlay windows, D-427); `Scene::quads()` lets tests check what was drawn (D-420).

### No new primitive for shapes quads can make

- **There is no line, arc or path primitive.** Diagonal and curved shapes are built from quads: the diff divider's bands as 1 px columns eased with smoothstep (D-058), the Git graph as runs of 2 px quads (D-153, D-155), the check mark as a glyph. Arcs and waves are round quads placed along the path every 0.3 to 0.4 px (about 70 for a 12 px spinner, about 1,000 for a 400 px wave), whose union reads as one stroke with round caps (D-404, D-406). Don't add a primitive for such shapes.
- **A genuinely new primitive needs a decision** and follows `rendering.md` §9. The ones added that way are the backdrop blur, groups and surfaces, below. (D-058, D-138, D-266, D-333)

### Shadows and blurred quads

- `Quad::blur > 0` makes a quad a soft shadow or a soft round fade (D-008, D-362). The blur uses Evan Wallace's closed form for a Gaussian-blurred rounded rectangle (as GPUI does): exact along x with `erf`, four samples along y, σ a third of the blur so the falloff fits the quad's margin and an edge stays at half strength. It replaced a signed-distance fade (`1 - smoothstep(-blur, blur, d)`) that kept corners as dark as edges, so they looked doubled; a real blur is lighter at the corners. (D-200, maintainer)
- Popup windows no longer draw their own shadow; the system draws it (D-201). The Gaussian shader serves everything else (tooltips, sticky headers, in-window overlays). (D-200)

### Backdrop blur

- **`Backdrop` on a scene layer** (`scene.backdrop(..)`) is a progressive blur: the strip is copied out of the target, a dual-filter downsampled pyramid is built, and the composite samples a level rising toward the top edge with a tent filter and mixes in the tint; the layer's content then paints sharply over it. The mask fades as t² from the top edge, for blur and tint alike. `Backdrop::overlay` (`Panel::backdrop_overlay`) adds a color at its alpha at the top, fading linearly to nothing. (D-138, D-139, maintainer)
- The main pass splits only at layers with backdrops, and blur textures are cached by size. Cost: 0.39 to 0.42 ms against 0.29 to 0.36 ms per 2400×1520 frame with one 2400×88 strip at 2×. (D-138)
- **Partial redraws stay exact:** damage touching a backdrop widens to the whole strip (only its uncovered parts are added, unmerged, so a widget damages all it changes itself: D-1798335386), and `scroll_rect` repaints the strip and wherever a blit lays blurred pixels. (D-138)
- The blur was first parked in the renderer and kit-spike with no use in the app (D-140, maintainer); its first use is the tool windows' blurred headers and feet, which added `Backdrop::from_bottom` and `Backdrop::strength` (D-223, D-224; see the UI framework guide).

### Glass

- **`scene.glass(Glass { .. })` draws frosted glass lit by what's around it**: a backdrop with a rounded shape and its own shader (`glass.wgsl`), blurring what's under it in two small passes rather than the backdrops' pyramid, as a pass costs more than its pixels (D-1798334873). No refraction (maintainer). Its colors come from the theme's `glass.*` keys; the light's direction is the shader's. (D-1798329864)
- **It reads `reach` px past its bounds**, so all of `Glass::area()` is repainted whenever any of it is. (D-1798329864)
- **Use few.** About 0.5 ms each in a 2400×1520 frame on an M4 Max: 0.8 ms with none, 1.3 with one, 3 with four, 12 with twenty, over a 120 Hz frame. (D-1798329864)

### Groups (offscreen composites)

- **`Scene::push_group(bounds, opacity, offset)` / `pop_group`** draw a subtree into an offscreen texture and composite it. Groups nest and are recorded as which group each layer belongs to (`Group`). The renderer draws a group's layers into a texture of the target's size and format (one per nesting depth, cleared to transparent), so primitives keep their positions, clips and scissors, and the quad and glyph shaders are unchanged. `group.wgsl` composites the texture into the parent within its bounds moved by its offset (whole device pixels), clipped, times its opacity, premultiplied. (D-266, maintainer)
- Partial redraws work: the group pass and the composite both use the damage scissors. A backdrop inside a group blurs what was there before the group. Textures are freed after 240 frames without a group. GPU tests are in `oxide-render/tests/group.rs`. (D-266)
- Measured (2400×1520, 2,000 quads, a 600×200 group at half opacity): median 0.43 ms against 0.45 ms without, within noise; about 14.6 MB per nesting depth while groups are drawn. (D-266)
- **`Scene::push_group_scaled`** draws a group scaled about an anchor (menus and dropdowns scaling in and out). When scaled, `group.wgsl` samples the texture bilinearly by hand (four texels, since the texture has no sampler); unscaled groups still read exact texels. (D-1139, maintainer)

### Surfaces (frames produced elsewhere)

- **`scene.surface(id, bounds, opacity, radius)` draws a frame produced elsewhere** (live previews, diagrams, the shader preview). A process-wide registry (`surface.rs`) holds them: a producer's `Surface` handle sets `Frame`s, each a new generation with the rect that changed if it is known. The renderer keeps a texture per surface and uploads only what changed since the generation it has (dirty rects merged; everything for a new size or a missed generation), then draws it between the layer's quads and glyphs (`surface.wgsl`: scaled, linear filtering, optional rounded corners, opacity; premultiplied out, sRGB in as everything else). It follows the §9 recipe plus one bind group per surface. (D-333, maintainer)
- Rejected: frames in the color atlas (1024², shared with emoji, cleared on overflow), and IOSurface to Metal import (zero-copy but macOS-only and an escape into wgpu-hal). Uploading is fast enough: a whole 1206×2622 frame (12.6 MB) uploaded and drawn in a median 2.07 ms (p95 2.61), a 400×120 dirty rect in 0.39 ms (p95 0.66), into a 2400×1520 target on an M-series Mac. Revisit zero-copy only if it is needed. (D-333)

### Blits

- **`Renderer::blit` moves back-buffer pixels for scrolling** with two GPU copies through a same-sized scratch texture, because a texture can't be copied onto an overlapping region of itself. (D-050)
- **The blit clips the scrolled rect to both textures.** A scrolled rect is measured in the layout's size, which during a resize or zoom step can be ahead of the back buffer's; unclipped, wgpu panics. The next frame repaints at the new size anyway. (D-361)
- The scene drops quads and sprites outside the frame's damage rects (D-366); the rules for using that are in the UI framework guide.

## Color and blending

- **Blend in sRGB space:** the surface format is `Bgra8Unorm`, not `Bgra8UnormSrgb`. Linear-space blending makes light-on-dark code text look thin. Revisit with gamma-correct text (contrast and gamma tuning as Skia and DirectWrite do), which LCD antialiasing will force. (D-009, D-069)
- **LCD subpixel antialiasing is deferred** to the Windows and low-DPI Linux work: macOS dropped it in 10.14 and grayscale looks right at 2×. Building Skia and Vello versions of the same scene for comparison was deferred at the same time, since the custom renderer cleared its budgets by a wide margin, and later dropped (D-1100). (D-016, D-069)
- **Icons are recolored for themes in `oxide_render::set_icon_palette`**, which swaps `#rrggbb` values in the SVG source before parsing, cached per palette generation (D-339). The light theme's text weight hasn't been re-measured against Core Text: dilation doesn't depend on color, but dark-on-light reads differently from light-on-dark (D-339, D-069).

## Text

### Shaping and rasterizing

- **parley shapes, swash rasterizes.** parley brings HarfRust shaping, bidi, font fallback and ligatures through fontique; swash's `Render` gives outlines, subpixel offsets and color glyph sources in one call. Revisit if swash falls behind skrifa on font formats. (D-010)
- **Font files stay loaded once used.** parley forgets a font file not used in its last 128 layouts, and loading it again makes a new blob (a new id: shaping data, `TextSystem::fonts` entry and glyphs made again; a help line with `▸` and `⌥` took up to 300 ms). `TextSystem::new` makes the source cache shared (`make_shared`), which gives back the blob `TextSystem::fonts` still holds. (D-1797340031)
- **Each glyph is rasterized at 4 horizontal subpixel bins** so monospace advances stay even, and **baselines snap to whole physical pixels.** (D-011)
- **`TextStyle::cell_grid` rounds each cluster's advance to whole device pixels after shaping** (`snap_to_grid`), so every column draws a letter at the same subpixel phase. It is on for the editor and anything that must line up with it (in-place rename), off for UI text. At 2× a 13 px JetBrains Mono cell becomes 16 px, lines 2.6% wider. (D-102, maintainer)
- **Positions:** `ShapedLine` records `(byte offset, x)` per cluster, once per shaped parley `Run` (not per `GlyphRun`, which is a style span within a run), and per line when a run wraps. `x_for_byte` places carets and selections, `byte_for_x` and `byte_at` hit-test, and `line_box` places decorations on wrapped prose. Left-to-right only for now. (D-027, D-038, D-086, D-087)
- **Styles per span:** `SpanStyle` and `TextSystem::shape_line_styled` add bold, italic (real faces through fontique; synthetic skew or embolden when a family lacks one, both part of the glyph cache key), underline and strikethrough (the font's metrics, drawn as whole-pixel quads in `paint_line`), and a `family` per span. `TextStyle::weight` takes CSS weights (400, 500, 600, 700); `TextStyle::line_height` of 0 means the font's own (parley's `MetricsRelative`). (D-079, D-085, D-128, D-135)
- **Span ranges are fitted to whole characters** before shaping, and spans past the end dropped, so stale spans can't make parley panic slicing inside a character. (D-144)
- **`paint_line` culls glyphs by pen position allowing a glyph's size of ink on either side,** since some glyphs (the second `:` of `::`) draw left of their pen (D-142). Its clip test compares positions in the same moved space as the clip; comparing unmoved x with a moved clip dropped an offset overlay's text (D-427).
- **Fading text out:** `TextSystem::paint_line_fading_out(scene, line, origin, from, to)` paints a line whole up to `from`, then each device-pixel column on its own clip at its own opacity, down to nothing at `to`. The fade is smooth across glyphs and shows whatever is underneath without knowing its color. (D-1082, maintainer)

### Paragraphs and wrapping

- `shape_block` wraps a paragraph to a width (D-085). For text that re-wraps on resize, use **`TextSystem::prepare_block`** to shape once into a `TextBlock` (parley's layout: font matching, fallback, glyphs) and **`wrap_block`** to break it into lines at a width; only line breaking depends on the width, and a prepared block wraps exactly as shaping afresh would. (D-268, maintainer)
- **`TextSystem::wrap_block_stable` returns the range of widths a wrap holds at.** Greedy breaking keeps its breaks from its widest line's content (measured without hanging whitespace, as parley's `next_x - hanging <= max`) up to where some line could take the next line's first unbreakable stretch (under-estimated as the next line's leading ASCII letters and digits, else its first cluster, so the range is never wider than the truth). An emergency mid-word break gives no range. `DocPopup` keeps each paragraph's last wrap with its range and wraps again only outside it; tables that fit at natural widths keep their layout at any width as wide; laid-out lines are shared (`Rc`), not copied. A test sweeps widths in half pixels over 1,000 checks (Inter and monospace, punctuation, a URL, CJK, code spans) for identical rows. (D-286, maintainer)
- **Word breaking for Chinese, Japanese, Thai, Lao, Khmer and Myanmar uses dictionaries shipped as a data file**, loaded the first time a layout needs one, not compiled in (parley's `complex-scripts` feature measured +3.85 MB on a stripped release binary). (D-1144, maintainer)
  - `oxide-render`'s `build.rs` reads ICU4X's baked dictionaries (`icu_segmenter::provider::Baked`, a build dependency only) and writes `OUT_DIR/segmenter-dictionaries.bin` (3.78 MB: the magic `OXSDICT1`, then each dictionary's marker, its attribute `cjdict`, `thaidict`, `laodict`, `khmerdict` or `burmesedict`, and its `u16` trie).
  - `dictionaries::get` reads the file once (from the app's `Contents/Resources`, beside the program, or the build's `OUT_DIR`), leaks it, and serves each trie as a static `DataPayload` through `DataProvider`. A missing dictionary must be `IdentifierNotFound`: any other error makes parley panic.
  - `TextSystem::build` sets the provider only when the text has a character of those scripts (`dictionaries::needed`, fast for ASCII).
  - `cargo xtask app build` finds `oxide-render`'s `OUT_DIR` in cargo's JSON messages and keeps the file beside the binary; `assemble` copies it into Resources. Without the file such text has no word boundaries (Thai doesn't wrap), silently, in release builds.
  - Measured: first load 0.57 ms; `needed` on a 6.4 KB non-ASCII line 11 µs. Revisit if parley's `DictionaryProvider` changes (LSTM models) or the Linux and Windows packages need the file somewhere else.

### Text weight matched to the platform

- **`oxide_render::GlyphRendering` matches text weight to the platform.** On macOS glyphs are unhinted with 0.125 logical px of dilation (swash's `embolden`, in physical px and part of `GlyphKey`, so 1× and 2× don't share bitmaps); other platforms are hinted and undilated until compared with DirectWrite and FreeType. Measured with `render-spike`'s `text-sample` against `tools/coretext-sample.js` by total ink: 0.76 to 0.85× Core Text's before, 0.88 to 1.04× after. **Re-measure the same way before changing rasterization.** Revisit a size-dependent dilation if text of 20 pt or more at 1× looks light. (D-069)
- **swash's `Outline::embolden` can dilate the wrong way.** It picks its direction from one shoelace sum over all contours, which comes out backwards for multi-piece glyphs such as JetBrains Mono's `i` (which shrank to 0.60× Core Text's ink). Before rendering, compare swash's sum with the real orientation (each contour's signed area, as FreeType's `FT_Outline_Get_Orientation`) and pass a negative strength where they disagree. A test checks that dilation grows every printable ASCII glyph. Revisit: report it upstream. (D-103)

## Fonts

- **The editor font is JetBrains Mono through system lookup, with Menlo as fallback;** ligatures are on (parley's default; IntelliJ ships them off). Of the to-dos recorded then, ligatures became a setting (`TextStyle::ligatures`, D-589); bundling JetBrains Mono (OFL) so rendering and golden images don't depend on installed fonts is still open. (D-018)
- **The UI font is Inter 4.1, bundled as three static TTFs** (Regular, Medium, Bold, in `crates/oxide-render/fonts/`) and registered at startup; `theme::UI_FONT` starts with Inter. Static, not the variable font: when Inter was chosen, rasterization didn't pass variation coordinates, so a variable font would have drawn every weight as its default instance. It does now (each run's normalized coordinates are keyed in `GlyphKey` and given to swash, D-557, below), so what's left before switching is to re-measure the variable font's weight against Core Text. Revisit when other weights, optical sizing or a smaller download are wanted. (D-135, D-136, maintainer; D-557)
- **Fonts from files are registered under a private family name:** `TextSystem::register_font(family, bytes)` uses fontique's `FontInfoOverride`, so an installed font of the same name never stands in. `oxide_render::font_face_bytes` copies one face out of a collection as a font of its own (so faces of the same weight and style don't collide); `font_characters` reads a face's cmap through swash; `font_faces` reads family, style, weight and monospace through usvg's font database. Registered faces stay until the app quits (no text system is at hand when a tab closes). The font viewer uses these and draws with the text system's own glyphs, not a rasterized SVG. (D-532, D-545)
- **Variable fonts:** `font_axes` lists a face's `fvar` axes through swash (tag; the font's own name or "Weight", "Width", "Optical size", "Slant", "Italic"; range; default; hidden axes left out). `TextSystem::shape_line_varied` shapes at chosen values (parley's CSS `font-variation-settings`); it is a separate method because `TextStyle` is built literally in dozens of places. Each run's normalized coordinates are stored in `TextSystem::coords` by hash and `GlyphKey` carries the id, so instances are cached apart; swash rasterizes at those coordinates. (D-557, maintainer)

## The glyph atlases

- **Two atlases:** mask (R8, 2048², tinted with the text color) and color (RGBA8, 1024², straight alpha, drawn by `color_sprite.wgsl`). (D-019, replacing D-012)
- **When an allocation fails, evict what this frame hasn't drawn.** `TextSystem::place` frees that atlas's entries not drawn in the current frame (each `GlyphEntry::used` records its last frame; `end_frame` counts frames; etagere's `deallocate`) and retries. This is safe mid-frame: nothing drawn this frame refers to them, and submitted frames read the atlas before new uploads land. (D-1083, replacing D-019's reset)
- **Only a frame whose own glyphs don't fit still overflows.** Then the frame isn't presented and the next is drawn whole with a reset atlas, once (`Top::atlas_redraw`; no loop if it can't fit even when empty). Snapshot frames that are painted but not rendered end with `TextSystem::discard_frame`, and `snapshot_image` repaints a window whose paint filled an atlas. Tested by `atlas_overflow_resets_after_frame`. (D-1083, D-019)
- Why: resetting the whole atlas after a frame (D-019, which cleared the atlas and its cache entries in `TextSystem::end_frame` and asked for another frame with `FrameStats::needs_redraw`) left a retained window missing glyphs until something repainted them, and redrawing everything on each reset dropped frames: variable-font sliders filled the 2048² mask atlas every five or so positions. Measured: dragging Inter Variable's Weight slider four times reset the atlas 62 times before, none after; a slider step costs about 1.8 ms of shaping and rasterizing. Never clear an atlas mid-frame: uploads would overwrite texels sprites already point at. Revisit if one frame ever needs more than an atlas holds (a bigger atlas or a second page). (D-1083, D-019)

## Icons, SVG and images

- **`oxide_render::Icon` parses an SVG once** (resvg); `TextSystem::paint_icon` rasterizes it at its exact device size, un-premultiplied into the color atlas, and draws it as a color sprite: no new primitive. (D-112)
- **`oxide_render::SvgImage` parses an SVG once with the bundled Inter** (resvg's `text` feature: fontdb and rustybuzz, pure Rust, no system fonts) and rasterizes it to a width, straight alpha; rasters are cached by width. Used for diagrams. Measured on an M4 Max: a flowchart at 2× in 1.7 ms, a sequence diagram in 7.3 ms. `SvgImage::parse_with_fonts` lays out SVG text with given fonts only. (D-384, D-532)
- **Images decode with the `image` crate** (pure Rust, MIT/Apache, MSRV 1.88), with only the PNG, JPEG, GIF, WebP, BMP and ICO decoders. (D-532)
- **Pictures shown smaller than their size are shrunk by area averaging** (`viewers::shrink`) to exactly the device size, in linear light, premultiplied, separably. The GPU's bilinear sampler without mipmaps drops 1 px lines when shrinking about 4×. A pyramid of halvings (down to about 64 px) is built the first time a picture is shown smaller, and the exact copy is made from the smallest halving at least as large, on a worker thread. While it works, the nearest ready copy stands in, GPU-scaled; the view checks for the result every 16 ms only while a job is out, and during a live resize no job starts until the size has held for 120 ms. Measured on 4000×3000 (release): the halvings about 45 ms; an exact shrink from full size to 2100×1575, 47 ms; from the 2000×1500 halving to 1100×825, 11 ms. The viewers themselves are in the editor guide. (D-541, maintainer)

## The shader preview renderer (`oxide_render::shader_preview`)

- **`ShaderPreview` runs on its own thread with its own headless wgpu device,** so a slow or hung shader can't stall the UI's queue; a frame costs a read-back and an upload into a `Surface`. `set_program` compiles a WGSL `Program` (a fragment stage, and a vertex stage or OxIDE's own on bind group 3); `render(View)` draws a frame into the surface and calls the wake; queued renders collapse into the latest. Errors are caught in error scopes and reported, never panicking. Mechanics are in `rendering.md` §7.1. (D-553)
- Meshes: a 64×64-quad plane and a 64×32 UV sphere (yaw and pitch, perspective with depth). The plane sits mid-depth (`projection` maps z by 0.25 about 0.5) so a vertex stage lifting it isn't clipped; the sphere's camera is at 4.2 and its field of view widens in a tall picture. naga validation errors are shown by cause, without internal handles. (D-553, D-555)
- **Uniforms are filled by name:** the built-ins `time`, `resolution`, `mouse`, `frame`, `mvp`, `model`, `view` and `projection` (case, underscores and the prefixes `u_`, `u` and `i` ignored); any other takes the view's value of that name, else 1 (matrices: identity), written in its type. `Program::animated` (the shader reads `time` or `frame`) tells the UI to ask for a frame every frame. (D-553)
- Measured: a 1600×1200 sphere rendered and read back in a median 1.02 ms, worst 1.24 ms (M-series, release, the ignored test `bench_a_frame`); the UI's upload of that size is about 1.3 ms (D-333). (D-553)
- **Metal goes through wgpu's shader passthrough** (`Program::native`, Metal source for both stages), not a second renderer. The device asks for `PASSTHROUGH_SHADERS` where available; elsewhere the preview says Metal needs a Mac. wgpu-hal's Metal backend assigns buffer slots in layout order (bind groups, then entries) and vertex buffer *i* at slot 30 − *i*: a Metal `[[buffer(n)]]` is group 0 binding *n*, skipped slots get small empty buffers, and the mesh is at slot 30. (D-556)
- **Metal source is compiled through the Metal API first** (`check_native`; `objc2-metal` and `objc2-foundation`, macOS only, at wgpu-hal's versions) to get the compiler's messages: `program_source:L:C: error: …` lines become `CompileError`s, whereas wgpu only says "Failed to generate the backend-specific code". `PreviewEvent::Compiled` carries `CompileError`s, so the platform never learns Metal's format. Unexplained but kept: without this first compile, wgpu's passthrough compile of valid source failed 2 runs of 2; with it, 6 of 6 succeeded (a guess: Metal's runtime compiler wants the system default device made first). (D-556)
- Converting GLSL and shading languages to a `Program` lives in `oxide-lang-shaders` (languages guide), and the preview pane in the run, debug and test guide. (D-554, D-555)

## Superseded and historical decisions

- D-012: one R8 atlas, color glyphs drawn as monochrome masks, no eviction; replaced by D-019's two atlases, whose reset is in turn replaced by D-1083's eviction.
- D-013: a per-line shaping cache keyed by line index (shaping about 2.2 ms on a full miss, about 0.5 ms steady); replaced by content-hash keyed caches in the editor (D-036).
