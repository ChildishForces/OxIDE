# How OxIDE draws a frame

This document explains `crates/oxide-render` end to end: what happens between "the UI wants to show something" and "pixels are on the screen". Read it before changing the renderer. The decisions behind each choice are D-007 to D-018, collated in [`contributing/rendering.md`](contributing/rendering.md) (the animation primitives, D-014, in [`ui-framework.md`](contributing/ui-framework.md), and redrawing on demand, D-015, in [`input-and-platform.md`](contributing/input-and-platform.md)); this file explains the mechanics.

```
 ┌──────────────── CPU, every frame ────────────────┐   ┌──────── GPU ────────┐
 │ UI code                                          │   │                     │
 │   └─ Scene::quad / TextSystem::paint_line  ──┐   │   │                     │
 │         │ (cache miss)                       │   │   │                     │
 │         ├─ parley: shape line → glyph runs   │   │   │                     │
 │         └─ swash: rasterize glyph → atlas    │   │   │                     │
 │                         (pending upload)     ▼   │   │                     │
 │ Renderer::render                    Scene layers │   │                     │
 │   1. upload new glyphs  ─────────────────────────┼──►│ R8 atlas texture    │
 │   2. write Globals uniform ──────────────────────┼──►│ uniform buffer      │
 │   3. flatten layers → instance buffers ──────────┼──►│ vertex buffers      │
 │   4. encode render pass: per layer, ≤3 draws ────┼──►│ quad/sprite shaders
 │   5. submit                                      │   │   → swapchain image │
 │ Queue::present ──────────────────────────────────┼──►│ displayed on vsync  │
 └──────────────────────────────────────────────────┘   └─────────────────────┘
```

---

## 1. Coordinate spaces

The UI and the GPU use different units, and mixing them up is the most common way to get blurry or misplaced output. There are three spaces:

| Space | Unit | Used by |
|---|---|---|
| **Logical px** | Device-independent points. 1 logical px = `scale` physical px (2.0 on Retina). | All UI code: `Rect`, `Quad`, `Scene::push_clip`, `paint_line` origins |
| **Physical px** | Actual framebuffer pixels | Shaped glyph positions (`ShapedLine`), `Sprite` bounds and clips, the swapchain size |
| **Clip space (NDC)** | −1..1, y up | Only inside the vertex shaders |

- **Conversion.** `Scene::scale` holds the ratio. Quads stay logical all the way into the shader, and `quad.wgsl` multiplies by `globals.scale`. Glyphs are converted to physical px on the CPU in `paint_line`, because that is where they get pixel-snapped (§4.3).
- **Origin and axes.** The origin is top-left and y points down. Both shaders map physical px to NDC with `pos / viewport * (2, -2) + (-1, 1)`.

---

## 2. The scene: what a frame is made of

`Scene` (`scene.rs`) is plain data, rebuilt from scratch every frame. Nothing in it refers to GPU resources, so building it is cheap and can be tested without a GPU.

```text
Scene
 ├─ scale: f32
 ├─ clip_stack: Vec<Rect>        (logical px; the top entry is the current clip)
 └─ layers: Vec<Layer>           (painted back to front)
      └─ Layer { backdrops: Vec<Backdrop>, quads: Vec<Quad>, sprites: Vec<Sprite> }
```

### 2.1 Primitives

There are only two primitive types. Everything an IDE draws reduces to one of them.

**`Quad`** is a rectangle with optional rounded corners, border and blur. It is 80 bytes, five `vec4`s:

| Field | Meaning |
|---|---|
| `bounds` | Position and size, logical px |
| `clip` | The clip in effect when it was submitted, logical px |
| `background` | Fill color, straight alpha |
| `border_color`, `border_width` | Inner border; width 0 means no border |
| `corner_radius` | Clamped to half the smaller side in the shader |
| `blur` | When > 0, the quad becomes a **soft shadow**: a Gaussian blur of the rounded box (σ = `blur` / 3, so it fades out `blur` px beyond the edge; Evan Wallace's closed form, corners lighter than edges as a real blur's, D-200) |

Builder helpers keep call sites short: `Quad::fill(rect, color).rounded(8.0).border(1.0, c).blur(14.0)`.

**`Sprite`** is a glyph. It is 64 bytes, four `vec4`s:

| Field | Meaning |
|---|---|
| `bounds` | Destination, **physical px**, already snapped |
| `clip` | Physical px |
| `uv` | Source rect in atlas **texels**, not normalized |
| `color` | Text color; its alpha is multiplied by the glyph's coverage |

UI code never builds sprites directly. `TextSystem::paint_line` creates them.

**`Backdrop`** (D-138) isn't drawn from instances like the other two. It's an effect on what's already drawn: a progressive blur of the pixels under `bounds` (strongest at the top edge, `radius` logical px, none at the bottom; the mask fades out from the top with a quad-out curve, t²), tinted toward `tint` by the same curve, then a plain `overlay` colour gradient on top (its alpha at the top edge, linear to transparent at the bottom), as macOS 26's scroll edge effect. `from_bottom` turns it upside down: strongest at the bottom edge, for a panel's foot (D-223); `strength` (0 to 1) scales the blur, tint and overlay together, to fade it in and out (D-224; a tree's foot by the scroll left, D-226). `scene.backdrop(b)` starts a new layer with it, so whatever is drawn next paints sharply over the blur. It needs the target's texture as a source (`render_region`'s `source`); without one it's just its tint.

**`Glass`** (D-1798329864) is a backdrop of another shape: a rounded piece of frosted glass, macOS 26's without the refraction. `scene.glass(g)` starts a new layer with it, as `backdrop` does. The renderer blurs `g.area()`, the glass's bounds grown by its `reach`, in two small passes of its own, and `glass.wgsl` draws within the bounds: what's under it, blurred by `blur`, a little more saturated, under `tint`; a glow just inside the edge, the colour found `reach / 2` past the nearest edge, where that is colourful or brighter than the glass; and the rim, a hairline `outline` (over what's behind, not over the tint) with the `highlight` inside it, brightest and widest facing a light at the top left, less so opposite, taking the surrounding colour. With corners tighter than a capsule's, that light gathers at the corners and fades along the straight edges, within about 10 px (`corners` in the shader); where none falls, the rim still shows about a quarter of the highlight (`RIM_BASE`), a faint border all round. `strength` scales the glow and highlight (a disabled control's); `turn` takes the light round the rim, `shine` lights all of the rim up, and `grow` draws it larger about its centre without changing what it reads (so its blur texture is kept while it's animated). Because it reads past its bounds, everything in `area()` must be repainted together (`Widget::backdrop_area` returns it). In a group it reads the group's own content, not what the group covers, so a button in a dialog fading in looks as it will once it's open. Without a source it's its tint.

**Surfaces** (D-333) are images that change often: a live preview's frames. `scene.surface(id, bounds, opacity, radius)` draws surface `id`'s latest frame into `bounds`, scaled to fit with linear filtering, over its layer's quads and under its glyphs (`SurfaceQuad`: bounds, clip, opacity and corner radius; 48 bytes). The scene stays plain data: the pixels are in a process-wide registry (`surface.rs`), where a producer's `Surface` handle puts each `Frame` (straight-alpha sRGB RGBA8, with the rect that changed if it knows it) under a new generation, from any thread. The renderer keeps a texture per surface (`Rgba8Unorm`, sampled as stored: blending stays in sRGB space) and the generation it last uploaded; drawing a surface whose generation moved on uploads the dirty rects since (merged), or all of it for a new size or a gap in what it knows. Dropping the `Surface` removes it; renderers let its texture go on their next frame. One draw call per surface (its texture is its own bind group). Cost (`tests/surface.rs`' ignored bench, M-series GPU, a 2400×1520 target, GPU waited): a whole 1206×2622 frame (an iPhone at 3×, 12.6 MB) uploaded and drawn in a median 2.07 ms (p95 2.61); a frame with a 400×120 dirty rect 0.39 ms.

**`Group`** (D-266) isn't a shape either: it's how a part of the frame is composited. `push_group(bounds, opacity, offset)` … `pop_group()` marks the layers in between as the group's (groups nest). The renderer draws them into a texture of their own, the target's size and format, cleared to transparent, at the same positions (so quads, glyphs, clips and scissors are unchanged). It then composites that texture into what's under it (the target, or the enclosing group's texture) with `group.wgsl`: within `bounds` moved by `offset` (whole device pixels, outward), clipped to the clip in effect at `push_group`, each pixel reading the texel `offset` behind it, times `opacity`, blended premultiplied. `push_group_scaled(bounds, opacity, offset, scale, anchor)` (D-1139) also scales the composite about `anchor` (a menu growing from the corner it opens from): its bounds shrink about the anchor, and each pixel reads the texture filtered (four texels by hand, bilinear; outside the texture transparent, so the edge fades); unscaled groups still read exact texels.
- Because the shaders output premultiplied colour, a group at opacity 1 gives the same pixels as drawing directly (within one 8-bit step).
- At lower opacity its parts fade as one image: where one of its quads covers another, the one underneath doesn't show through, unlike lowering each colour's alpha.
- Backdrops inside a group blur the target as it was before the group, not the group's own content (`Glass` reads the group's).
- A group texture costs the target's size in memory (about 14.6 MB at 2400×1520) for each nesting depth. They're kept while groups are drawn and let go after 240 frames without one.

### 2.2 Layers: painter's order without a depth buffer

Draw order is: all quads of layer 0, then its mask glyphs, then its color glyphs, then the quads of layer 1, and so on. Within a layer, text always paints over rectangles. That is the right default: backgrounds, highlights and selections go under text.

When something must cover text that was already drawn (a popup, a tooltip, a drag image), call `scene.push_layer()` first. Everything submitted afterwards paints above everything submitted before. The spike's completion popup works this way.

The cost is at most **3 draw calls per non-empty layer**: quads, mask glyphs, then color glyphs (emoji). A typical IDE frame has 1–4 layers, so 2–12 draw calls.

### 2.3 Clipping

- `push_clip(rect)` intersects `rect` with the current clip and pushes the result. `pop_clip()` restores the previous clip.
- Every primitive records the current clip *at the time it is submitted*:
  - `Scene::quad` intersects the quad's own clip with the current clip;
  - `paint_line` converts the current clip to physical px for each sprite.
- The fragment shaders `discard` pixels outside their primitive's clip.

**Why per-instance clips instead of GPU scissor rects?** A scissor rect is render-pass state, so every clip change would split a batch into another draw call. A tree, a gutter and an editor each need their own clip, so that would mean dozens of draws per frame. A per-instance clip costs 16 bytes and one comparison per pixel, and batching stays intact. Nested clips are just rectangle intersections done on the CPU.

`Rect::UNCLIPPED` is the "no clip" sentinel: ±1,000,000 px.

**Hairlines (D-1054).** A quad is never thinner than a device pixel. `Scene::quad` draws a plain fill (no corner radius, no blur) that's thinner than one on an axis as one device pixel there, on the whole pixel its centre is in, and widens a border thinner than one to one. Below a scale of 1 (80% zoom on a 1× screen is 0.8) a 1 px divider or border would otherwise smear faintly over two pixels, or show only once a drag snapped it. The pixel it takes is one the thin quad already touched, so damage, which rounds out to device pixels, still covers it.

**Origin (D-427).** `Scene::set_origin(o)` moves everything drawn after it by `o` (logical px, whole device pixels): quads and their own clips, pushed clips, backdrops, surfaces and groups in `Scene`'s methods, and sprites (text, icons) as they're added, by `o` in device pixels. `UNCLIPPED` stays unclipped. It lets a part of one window's tree draw in another window: an overlay painted in its own window at that window's top left. `paint_line`'s per-glyph clip test compares against the moved x. `clear` resets it.

### 2.4 Culling by damage (D-366)

A partial repaint draws every widget that touches a damage rect, and a widget draws all it shows: the editor repainted for a caret's row submits every visible row. The renderer's scissors would discard most of that after it was built and uploaded. So for a partial repaint the tree calls `Scene::set_damage(rects)`, and from then on:

- `Scene::quad` and `Scene::sprite` drop a primitive that reaches none of the rects (each grown 2 px for anti-aliased edges and the scissors' rounding out to device pixels; a quad's `blur` counts as part of it);
- `TextSystem::paint_line` returns at once for a line wholly outside them (a margin of the line's height around it);
- `Scene::shows(area)` tells a widget whether anything drawn in `area` could show, against the rects exactly (an area only touching one doesn't): the editor skips its minimap and pulls styles only for rows that show.

Nothing is culled inside a group (`push_group`), whose content is drawn elsewhere than it's shown, or in a full redraw.

---

## 3. Text: from string to positioned glyphs

Text goes through two stages with separate caches. Shaping turns a string into positioned glyph IDs. Rasterization turns a glyph ID into a coverage bitmap in the atlas.

### 3.1 Shaping (`TextSystem::shape_line`, parley)

Input: a string, color spans (byte ranges), a default color, a `TextStyle` (family list, size, line height), and the scale factor.

1. `LayoutContext::ranged_builder(font_cx, text, scale, quantize = true)` lays out directly in physical px. `quantize` rounds metrics so lines land on whole pixels.
2. Default styles are pushed: font family (a CSS-style list such as `"JetBrains Mono, Menlo, monospace"`), size, line height and default brush. Each color span is pushed as a `Brush` over its byte range. The brush type is our `Color`, so colors travel with the glyph runs.
3. `build()` then `break_all_lines(None)`. With no width limit, each `ShapedLine` is one visual line.

   **What parley does in this step:** itemizes the text by script and bidi level, resolves fonts through fontique (system fonts plus fallback for characters the primary font lacks, such as CJK or symbols), and shapes each run with HarfRust. Shaping applies kerning and ligatures; this is why `->` renders as a single arrow in JetBrains Mono. fontique's source cache is shared (`make_shared`): parley forgets a font file not used in its last 128 layouts, and a shared cache hands back the same blob (same id, so parley's shaping data and the glyph cache stay valid) instead of loading a new one (D-1797340031).
4. Each glyph run is walked and every glyph is recorded as a `ShapedGlyph`: font blob ID, font index within a collection, glyph ID, x/y in physical px, font size and color. The run's `FontData` (an `Arc`'d font blob) is stashed in `TextSystem::fonts` under its blob ID, so the rasterizer can find the font bytes later.

Output: a `ShapedLine` holding the glyphs plus `width`, `baseline` and `height`, all in physical px.

It also holds a cluster table, `(byte offset, x)` for each cluster plus an end entry (D-027):
- `x_for_byte(byte)` places carets, selections and highlights;
- `byte_for_x(x)` hit-tests clicks.

Only left-to-right text is supported for now.

**Word-break dictionaries (`dictionaries.rs`, D-1144).** Scripts written without spaces between words (Chinese, Japanese, Thai, Lao, Khmer, Myanmar) need ICU4X's dictionaries to find word boundaries and line breaks. They aren't compiled into the binary (parley's `complex-scripts` feature would add about 3.8 MB). Instead, `oxide-render`'s `build.rs` writes them from the data `icu_segmenter` bakes in to `OUT_DIR/segmenter-dictionaries.bin` (OxIDE's own format: each dictionary's marker, attribute and `u16` trie), and `cargo xtask app` copies that file into the app's `Contents/Resources`. When a layout's text has a character in one of those scripts (`dictionaries::needed`, nothing for ASCII), `build` hands parley a provider (`set_dictionary_provider`). The file is read on first use (0.57 ms, release), from the app's resources, beside the program or this build's `OUT_DIR`, and is kept for the program's life, so each layout borrows the tries for free. If the file isn't there, text lays out as it would without the dictionaries: debug builds then print `ICU4X data error: No segmentation model for complex script`.

**Styled spans** (`shape_line_styled`, D-079): a `SpanStyle` adds bold, italic, underline and strikethrough to a span's colour.
- Bold and italic are pushed as parley `FontWeight`/`FontStyle`, so fontique picks the family's real faces (JetBrains Mono and Menlo have them).
- If a family has no such face, parley reports a synthesis per run. Each glyph then records a skew (degrees) and an embolden flag. Both are part of the `GlyphKey`, and the rasterizer applies them through swash (`Transform::skew`, extra `embolden` of size/24).
- Underlines and strikethroughs come from the run's font metrics (`underline_offset`/`size`, `strikethrough_offset`/`size`). They are stored on the `ShapedLine` as decorations spanning the run, and `paint_line` draws them as quads: whole device pixels thick, on whole pixels.

**Cost:** shaping is the most expensive step per frame, at roughly 20–25 µs for a typical 60-character code line. **Callers must cache `ShapedLine`s.** The spike caches them per line index; the real editor will key on line content and version. A `ShapedLine` is only valid for the scale it was shaped at, so clear caches on `ScaleFactorChanged`.

**Text coming into focus (D-1798490788).** `paint_line_focusing(scene, line, origin, look)` paints each glyph with the opacity and blur (a Gaussian's sigma, logical px) `look` gives for its x in the line. There's no blur pass: a blurred glyph is its own rasterization in the mask atlas, at one of nine strengths (`BLURS`, 0 to 8 physical px; the step is part of the `GlyphKey`), larger by 2.5 sigmas a side. The caller's damage and clip must have that room. Color glyphs only fade. For a few words at a time (`EditorView::insert_spoken`), not a page.

**A font file's own faces (D-545).** `TextSystem::register_font(family, bytes)` adds a font file's faces to fontique's collection under a family name the caller chooses, whatever the file calls itself, so text can be shaped in exactly that file (the font viewer) without an installed font of the same name standing in. A collection's face is first copied out as a font of its own (`font_face_bytes`), so faces sharing a weight and style don't collide. Registered faces stay until the text system goes (the app quits); a family is registered once.

**Variable fonts (D-557).** `shape_line_varied(text, color, style, variations, scale)` shapes with a variable font's axes set (`variations` as CSS's `font-variation-settings`, `"wght" 650, "opsz" 32`, given to parley as `FontVariations::Source`). Each run's normalized coordinates (parley's `F2Dot14`s as `i16`s) are kept in `TextSystem::coords` under their hash, and a glyph carries that id (0 for the font's default) into its `GlyphKey`. So the same glyph at two instances is two cache entries, and swash's scaler rasterizes each at its coordinates (`normalized_coords`). `font_axes(data, index)` lists a face's axes (`FontAxis`: tag, name from the font's own strings, min, default, max), hidden ones left out.

**Shape once, wrap many times (D-268).** `prepare_block` shapes a paragraph once into parley's layout, kept in a `TextBlock`; `wrap_block` breaks it into lines at a width and reads them out. Shaping (font matching, fallback, glyph lookup) is most of the cost, so text re-wrapped at a new width, as a window resizes, costs only line breaking. A prepared block wraps exactly as `shape_block` shapes at that width (a test checks rows, clusters and glyphs at several widths). `wrap_block_stable` also returns the widths its wrap holds at (D-286): down to its widest line, and up to where a line could take the next line's first unbreakable stretch (under-estimated as its leading ASCII letters and digits, else its first cluster, so the range is never wider than the truth; none if a word was broken mid-way). A test sweeps widths in half pixels and re-wraps at the range's ends and middle.

### 3.2 Painting a line (`TextSystem::paint_line`)

Glyphs wholly outside the current clip are skipped, allowing a glyph's size of ink on either side of its pen: some draw left of their pen (JetBrains Mono's `::` alternates), and a glyph culled by its pen alone left a missing colon in partial redraws (D-142).

Painting is where glyphs become sprites. For each glyph:

1. **Position.** `x = origin.x * scale + glyph.x`. The line's y origin is rounded to a whole physical pixel, so baselines are crisp, and each glyph's own y offset is rounded too.
2. **Horizontal culling.** Glyphs fully outside the current clip are skipped before any atlas lookup. Long lines cost almost nothing when off screen.
3. **Subpixel bin.** `subpixel = floor(fract(x) * 4)`. (Code text sets `TextStyle::cell_grid` (D-102): each character's advance is rounded to whole device pixels after shaping, so every glyph has the same fraction and the same letter always uses the same bin.) The glyph is drawn at `floor(x)` using a rasterization offset by `bin / 4` px. With 4 bins, the error is at most 1/8 px, invisible but enough to keep monospace advances even. Without bins, text "wobbles" as it scrolls horizontally.
4. **Atlas lookup.** The cache key is `GlyphKey { font, font_index, glyph, size_bits, subpixel, blur, … }`. A miss calls `rasterize()` (§3.3).
5. **Sprite placement.** The glyph's bitmap carries a `left`/`top` bearing from the pen position, so the destination is `(floor(x) + left, baseline_y - top, w, h)`. Destination size equals bitmap size: one texel per pixel, no scaling.

`paint_line_with_opacity` multiplies each glyph's alpha. The popup fade uses it, because colors are baked into the shaped runs. `paint_line_fading_out` fades a line out to the right, each device pixel's column on its own clip at its own opacity (a tree label cut off by its details, D-1082).

### 3.3 Rasterization (`TextSystem::rasterize`, swash)

1. Look up the font bytes by blob ID, then build a `swash::FontRef` for the collection index.
2. Build a scaler at the physical font size with **hinting on**. Hinting snaps outlines to the pixel grid, which matters most for small UI text on 1× displays.
2b. **Matching the platform's text weight (D-069).** `TextSystem::rendering` (`GlyphRendering`) sets hinting and an outline dilation (`Render::embolden`). On macOS the default is **unhinted, dilated by 0.125 logical px** (0.25 device px on Retina), which matches Core Text's font smoothing: measured ink is 0.88–1.04× Core Text's across 11–20 pt at 1× and 2×, against 0.76–0.85× before. The dilation in physical px is part of the glyph cache key. **swash's emboldening can thin a glyph** (D-103): it judges "outward" from one winding sum over all points with the contours chained together, which a glyph in pieces (`i`: dot and stem) can get backwards. `swash_thinks_reversed` compares that sum with the real orientation (each closed contour's signed area, summed) and flips the strength where they disagree. Elsewhere: hinted and undilated, until measured against that platform's renderer.
3. `Render::new(&[ColorOutline, ColorBitmap, Outline])` tries sources in order: COLR vector emoji, then bitmap emoji (e.g. Apple Color Emoji `sbix`), then ordinary outlines. Format is `Alpha` (8-bit coverage), with `.offset(bin / 4, 0)` for the subpixel bin.
4. The resulting `Image` has `placement { left, top, width, height }`, data and a `content` kind:
   - `Mask` (8-bit coverage) goes to the **mask atlas**;
   - `Color` (straight-alpha RGBA, i.e. emoji) goes to the **color atlas**.
5. `Atlas::allocate` packs it (§4.1), and the result is cached in `TextSystem::glyphs` as a `GlyphEntry { kind, uv, left, top }`. Empty glyphs such as spaces are cached as `None`, so they are never rasterized again and never produce sprites. A failed allocation is *not* cached, so the glyph is retried after the atlas reset (§4.2).

`paint_line` routes each sprite by `entry.kind`:
- mask glyphs go into `Layer::sprites`, tinted with the text color;
- color glyphs go into `Layer::color_sprites`, with color `(1, 1, 1, opacity)` so the bitmap draws as-is.

---

## 4. The glyph atlas

### 4.1 Allocation (`atlas.rs`)

- There are two atlases, each an `Atlas` (CPU allocator) mirrored by an `AtlasTexture` (GPU) in the renderer:
  - **mask:** 2048×2048 `R8Unorm` (4 MiB);
  - **color:** 1024×1024 `Rgba8Unorm` (4 MiB).
- Space is managed by `etagere::AtlasAllocator`, a shelf packer.
- Each glyph gets 1 px of padding on every side. Sampling uses `textureLoad` (exact texels, §5.2), so padding isn't strictly needed for correctness, but it protects against neighbors bleeding in if we ever switch to filtered sampling (for example, scaled glyphs during zoom animations).
- `allocate` doesn't touch the GPU. It records a `PendingUpload { x, y, w, h, data }`. `Renderer::render` drains these at the start of the next submit, with `bytes_per_row = w * bytes_per_pixel`.

This split means rasterization can happen anywhere during scene building, and all uploads for a frame go to the GPU together with the frame's other data.

### 4.2 Capacity

The full 100k-line benchmark rasterized 380 glyph variants, using 3.4% of the mask atlas. A real session adds more scripts, sizes and UI fonts, but a 2048² atlas should comfortably hold a typical session.

**Eviction (D-1083).** Every glyph and icon entry notes the text system's frame it was last drawn in (`GlyphEntry::used`; `end_frame` counts frames). When `allocate` finds no room, `TextSystem::place` evicts the entries of that atlas the current frame hasn't drawn (`Atlas::deallocate`) and tries again. That's safe mid-frame: no sprite of this frame refers to them, and frames already submitted read the atlas before the next uploads land. So an atlas that fills (a variable font's sliders make a new instance of every glyph at each position) frees what's off screen and carries on, with no reset and no redraw.

**Overflow (D-019).** When `allocate` fails even after eviction (this frame alone fills the atlas):
1. The atlas sets `overflowed` and the glyph is skipped for this frame.
2. After submitting, `Renderer::render` calls `TextSystem::end_frame()`. That clears every overflowed atlas and drops its cache entries.
3. `FrameStats::needs_redraw` is set, and the next frame re-rasterizes only what is on screen. A retained window's frame left glyphs out of its damage, so the host doesn't present it and draws the next one whole (once: a frame whose glyphs don't fit even an empty atlas isn't retried; D-1083).
4. A scene painted and never rendered (a snapshot's frames while it waits) calls `TextSystem::discard_frame` instead, which resets a full atlas the same way.

The atlas is never cleared mid-frame. New uploads would overwrite texels that sprites emitted earlier in the same frame still reference.

### 4.3 Why snapping happens on the CPU

Glyph bitmaps are rasterized for an exact subpixel phase, so they must land exactly on pixel boundaries: any fractional destination would resample and blur them. Snapping in `paint_line` gives:
- sprite bounds that are whole numbers;
- a 1:1 texel-to-pixel mapping.

That is why sprites are in physical px while quads stay logical: quads have analytic anti-aliasing (§5.1) and don't need snapping.

---

### 4.1 Icons (D-112)

`Icon::from_svg` parses an SVG once (resvg's usvg). `TextSystem::paint_icon(scene, icon, origin, size, opacity)` rasterizes it with tiny-skia at the exact device size it's drawn at (`size × scale`, rounded). The raster is un-premultiplied, since the color atlas is straight alpha, and cached in the **color atlas** by (icon, device px). It's drawn as a color sprite at a device-pixel-snapped origin: the glyph pipeline, no new primitive. An atlas reset clears the icon cache with the color glyphs. A theme's icon palette (`set_icon_palette`, D-339: `#rrggbb` → `#rrggbb` pairs) is swapped into the SVG source before it's parsed for rasterizing; the cache is keyed by the palette's generation too, so a theme switch re-rasterizes icons as they're next drawn. `paint_icon_in(scene, icon, origin, size, color)` draws the icon's shape all in one color instead, for one on a colored fill, and caches a raster for each color (D-1798389895).

## 5. GPU side

### 5.1 `quad.wgsl`: signed-distance-field rectangles

**Vertex stage.** Each instance draws a 4-vertex triangle strip. The corner comes from `vertex_index` (`vi & 1`, `vi >> 1`), so **there is no vertex buffer, only the instance buffer**.

- The geometry is expanded by `blur` px on each side, so a shadow's falloff isn't cut off at the rectangle's edge.
- It outputs:
  - `local`: the pixel position relative to the quad's center;
  - `half_size`;
  - colors and params converted to physical px;
  - the clip as `x0, y0, x1, y1` in physical px.

**Fragment stage.**

1. **Clip:** `discard` if the fragment's pixel center is outside the clip.
2. **Distance:** `d = sd_rounded_box(local, half_size, radius)` is the signed distance from the rounded-rectangle edge: negative inside, positive outside, in px.
3. **Fill path** (`blur == 0`):
   - `coverage = clamp(0.5 - d, 0, 1)` gives a 1-pixel-wide anti-aliased edge;
   - the border is a second distance test, `d + border_width`, and `mix(border_color, background, inner)` blends across the inner edge of the border, on **premultiplied** colours (D-132): blending straight colours would darken a border's inner edge against a transparent fill (e.g. an island's corner ring).
4. **Shadow path** (`blur > 0`): `alpha = 1 - smoothstep(-blur, blur, d)`. This is a cheap approximation of a Gaussian-blurred rounded rectangle, and visually indistinguishable at UI shadow sizes. An exact erf-based blur is a drop-in replacement if needed.
5. **Output** is premultiplied: `rgb * a, a`.

### 5.2 `sprite.wgsl`: glyphs

- **Vertex stage:** the same instance-only strip. Bounds are already physical px, and the texel coordinate is interpolated across `uv`.
- **Fragment stage:**
  1. clip test;
  2. `coverage = textureLoad(atlas, floor(texel)).r`, an integer texel fetch with no sampler and no filtering;
  3. output `color.rgb * a, a` with `a = color.a * coverage`.

`color_sprite.wgsl` is identical except that it loads RGBA, multiplies by `color` (white × opacity), and premultiplies, because emoji bitmaps are straight alpha.

### 5.3 Blending and color

- Both pipelines use `BlendState::PREMULTIPLIED_ALPHA_BLENDING`: `dst = src + dst * (1 - src.a)`.
- `Color` is straight-alpha sRGB. The shaders premultiply on output.
- **The surface format is non-sRGB** (`Bgra8Unorm`), so blending happens on gamma-encoded values, as in browsers and native toolkits. This keeps light-on-dark text at its expected weight; D-009 has the full rationale and when to revisit it.

### 5.4 `Renderer::render` step by step (`renderer.rs`)

1. **Atlas uploads.** For both atlases, each `PendingUpload` becomes a `queue.write_texture` into its atlas rectangle. Rows are tightly packed; that is allowed for queue writes, whereas buffer-to-texture copies would need 256-byte row alignment.
2. **Globals.** The viewport (physical px) and scale are written to a 16-byte uniform buffer, bound at group 0 for both pipelines.
3. **Flatten.** All layers' quads are concatenated into `quad_data`, and all sprites into `sprite_data`, recording each layer's `(quad range, sprite range)`. The scratch `Vec`s are reused across frames, so steady-state frames don't allocate.
4. **Instance buffers.** One `write_buffer` per kind. `InstanceBuffer` starts at 64 KiB and grows to the next power of two when a frame needs more. It never shrinks; the high-water mark is the IDE's worst frame, which is fine.
5. **Encode** a single render pass that clears to the background color. For each layer:
   - quads: `set_pipeline(quad)`, bind the instance buffer, `draw(0..4, quad_range)`;
   - sprites: `set_pipeline(sprite)`, bind the mask atlas group, `draw(0..4, sprite_range)`;
   - color sprites: `set_pipeline(color_sprite)`, bind the color atlas group, `draw(0..4, color_range)`.

   Surfaces (D-333) are drawn between a layer's quads and its glyphs, one draw each with its texture's bind group; their new frames are uploaded first, at step 1.

   Instance ranges index straight into the shared buffers, so there is no per-layer buffer and no rebinding cost.
   A layer that starts with backdrops ends the pass first. For each backdrop whose strip a scissor touches, the strip (whole physical pixels) is copied out of the target into a cached blur texture and a pyramid is built: each level a dual-filter downsample of the one above (`backdrop.wgsl`'s `fs_down`). The pass then resumes with `Load`, and the backdrop is composited before that layer's quads: the pyramid sampled at a level rising toward the top (log2 of the radius in device px), with a 4-tap tent at that level's texel size, and the tint mixed in. At the strip's bottom edge it's the original pixels, so there's no seam. Without backdrops the frame is one pass, as before. Cost (2400×1520 frame, one 2400×88 strip, M-series GPU, CPU + GPU waited): about 0.06–0.1 ms more per frame. A piece of glass needs one softness only, so it has no pyramid: its copy is shrunk to a quarter (at 2×, `blur` 8: 4 px a texel, `fs_shrink`), then a 64-tap Gaussian blurs that at half the size again (`fs_frost`). About 0.1 ms for each 100×28 one (same frame, M4 Max; D-1798334873).
   Layers in a group (D-266) go to that depth's group texture instead: entering a group starts its texture cleared to transparent, and leaving it ends the pass and composites the texture into its parent's (the target, or an enclosing group's texture) within the scissors, innermost first. A frame drawn entirely in groups still clears the target. Cost (2400×1520 frame, 2,000 quads, a 600×200 group at half opacity, GPU waited): median 0.43 ms with the group and 0.45 ms without, p95 0.61 and 0.52 ms (noise; `group.rs`'s ignored bench).
6. **Submit**, then `text.end_frame()` (overflow reset, §4.2). Return `FrameStats`: counts, uploads, `needs_redraw`, and CPU encode time.

---

## 6. The frame loop (now in `oxide-ui`'s host; see [ui.md](ui.md))

```text
winit event ──► state change ──► window.request_redraw()
                                        │
RedrawRequested ─► update(dt): springs, momentum, scroll clamp
                 ─► build_scene()            (CPU: ~0.5 ms steady, ~2.2 ms all-miss)
                 ─► surface.get_current_texture()   ← blocks until a swapchain
                 ─► renderer.render(...)               image is free (vsync)
                 ─► window.pre_present_notify()
                 ─► queue.present(texture)
about_to_wait ──► still animating? request_redraw() : sleep (ControlFlow::Wait)
```

- **Presenting.** Present mode is `Fifo`, which syncs to the display. On ProMotion, presenting every frame drives the display at 120 Hz. Max frame latency is 2: at most one frame queued behind the one on screen.
- **Redraw on demand.** Frames are requested only while something moves: a spring that hasn't settled, nonzero momentum, the benchmark, or an input event. Otherwise the loop sleeps, which is how idle CPU stays at 0%.
- **Occlusion.** When the window is hidden, macOS reports `Occluded`. The host then polls at 10 Hz until a frame succeeds (D-022; ui.md §1.3).
- **Timing.** `get_current_texture()` blocks on vsync, so CPU time is measured as `build_scene` plus `Renderer::render`'s encode time, excluding the wait. Present intervals are measured between consecutive presents.

### 6.1 Animation primitives

- **`Spring`** is critically damped. Its `target` can change mid-flight and it keeps its velocity, so reversing a tool-window slide halfway is smooth. It integrates in fixed 1 ms substeps, so behavior doesn't depend on frame rate.
- **`Momentum`** is exponential velocity decay, used for kinetic scrolling with mouse wheels. Trackpads deliver their own momentum as pixel deltas, which are applied directly.

---

## 7. Snapshots and tests

`Renderer::snapshot` renders a scene into an offscreen texture in the same format as the swapchain, then reads it back:
1. `copy_texture_to_buffer`, with rows padded to `COPY_BYTES_PER_ROW_ALIGNMENT` (256 bytes);
2. `map_async`;
3. `device.poll(wait_indefinitely)`;
4. un-pad the rows and swizzle BGRA → RGBA.

`render-spike --snapshot out.png` writes this out as a PNG, without showing a window. This is the basis for golden-image tests: render a known scene and compare against a checked-in PNG with a small tolerance.

---

## 7.1 Shader previews (`shader_preview.rs`, D-553)

A shader file's live preview (D-552) is drawn off screen and shown as a surface (§2.1), so it costs a texture, not a process.

- **Its own device and thread.** `ShaderPreview::new(wake)` starts a thread that makes a headless wgpu device of its own, so a shader that's slow or wrong can't stall the UI's.
- **Requests.** `set_program(Program)` compiles; `render(View)` draws one frame. Renders queued behind each other collapse into the latest. Each result (`PreviewEvent::Compiled`, `Frame`) is reported with a call to `wake`.
- **The program is WGSL.**
  - **Stages:** a fragment stage, and a vertex stage or OxIDE's (on bind group 3, handing the fragment `uv` at location 0, the normal at 1 and the colour at 2). `OXIDE_FRAGMENT` is a fragment stage for a vertex shader with none beside it: the surface, flat, with a 24 px grid (D-1121).
  - **Uniforms:** described by the caller (`UniformBuffer`: group, binding, size, `Field`s by name, offset and `FieldKind`). The pipeline layout is built from that description, groups 0 to 3, each visible to both stages.
  - **Textures (D-1121):** `Program::textures` (2D float textures by name, group and binding) and `samplers` (group and binding; one linear sampler, clamped to the edge). A texture takes the image set for its name (`ShaderPreview::set_image`, straight RGBA8, its top row at `v` = 0 as WebGL uploads it), kept through programs; else the sample picture (`sample_image`: the meshes' gradient, soft blobs and a grid with dots, 512 px). Setting an image makes the program's bind groups again.
  - **Errors:** validation errors (a stage that doesn't link, an interface mismatch) are caught in error scopes and reported. The device's uncaptured-error handler only logs, so nothing panics on the thread.
- **The meshes.** The plane is 64×64 quads over clip space, filling the picture with `mvp` the identity. The sphere is a 64×32 UV sphere, turned by the view's yaw and pitch and drawn in perspective with a depth buffer. Both have their position, normal and uv at locations 0, 1 and 2, and a colour at 3 (four corners blended, warm at the top). Each is uploaded twice, `v` from the top and from the bottom: a program whose `y` runs up (`y_up`, GLSL ES's) gets the second, as GL's meshes have it.
- **Built-ins by name.** `time`, `resolution` (also `res`), `mouse`, `frame`, `pixelRatio` (`dpr`: the view's scale), `mvp`, `model`, `view`, `projection`, `modelView`, `normalMatrix` (the model-view's rotation, a `mat3` taking its corner) and `cameraPosition` (Three.js's names among them, D-1121) are filled in wherever a buffer declares them (case, underscores and a `u_`, `u` or `i` prefix aside). Every other field takes the view's value by name, else 1 in every component (a matrix: the identity). Matrix columns are written at their stride: 16 bytes for 3- and 4-row columns.
- **Native programs (D-556).** A `Program` with `native` set is in the GPU's own shading language (on macOS, Metal's). It's created through wgpu's shader passthrough, on a device that asks for `PASSTHROUGH_SHADERS` where the adapter has it.
  - **Stages:** both come from one source.
  - **Buffer slots:** its uniforms are group 0, binding *n* for buffer slot *n*, since wgpu-hal's Metal backend gives each stage's buffers slots in the layout's order. The mesh is vertex buffer 0, which is slot 30.
  - **Compiling:** before wgpu sees it, the source is compiled once through the Metal API (`check_native`, objc2-metal), for the compiler's own messages (`program_source:L:C: error: …`, placed by `native_errors`), because wgpu reports only that it failed. Without that first compile, wgpu's passthrough compile of the same, valid source failed every time in our tests; with it, it succeeds. The cause isn't pinned down.
  - **Errors** come back as `CompileError`s on their lines.
- **Read back** into the `Surface` as RGBA8 (`Rgba8Unorm`, sRGB-encoded values as everywhere). A 1600×1200 sphere renders and reads back in a median 1.02 ms (worst 1.24) on an M-series GPU (the ignored `bench_a_frame`).

## 7.2 Frames over a wire (`remote.rs`, D-893)

ADR 0023's frame-streaming spike. `Scene::encode` / `decode` carry a scene's layers (quads, mask and colour sprites, backdrops) and groups; `TextSystem::encode_uploads` takes the glyph pixels queued for the atlases (then resets an atlas that filled up, as a renderer's `end_frame` does), and `decode_uploads` queues them at the same texels on the other side, so a client never rasterizes or allocates: the server's atlases are the truth. Surfaces aren't carried. A new primitive (§9) needs its fields added here too.

## 8. Limitations and planned work

| Area | Today | Plan |
|---|---|---|
| Atlas full | Reset after the frame; one frame has missing glyphs (D-019) | Atlas pages if real workloads overflow repeatedly |
| LCD subpixel AA | Grayscale only | With gamma-correct blending; matters on Windows/low-DPI Linux (D-009, D-016) |
| Shadows | smoothstep approximation | erf-based if designers notice |
| Layer caching | Whole scene redrawn each frame | Render-to-texture for static layers if profiling demands it |
| Clip shapes | Axis-aligned rectangles only | Rounded clips if needed for e.g. rounded popups with scrolling content |

## 9. Adding a new primitive

1. Add a `#[repr(C)] Pod` struct to `scene.rs`, made of `vec4`-sized fields to keep WGSL alignment trivial, and a `Vec` of it to `Layer`.
2. Write `shaders/<name>.wgsl`. Use the same `Globals` at group 0, the instance-only triangle strip, and the clip test.
3. In `Renderer`:
   - add a pipeline via `create_pipeline` and an `InstanceBuffer`;
   - flatten it in step 3;
   - draw it in the layer loop at the right point in the order.
4. Document it here.
