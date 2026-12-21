# Viewers fixture

A project to try OxIDE's viewers on (D-532, D-538): open this folder and open each file. Every file is made by `generate.py` (Python's standard library, macOS's `sips` and `iconutil`, Homebrew's `cwebp`); run it again to remake them.

| Folder | What to try |
|---|---|
| `images/` | **Transparency** (the checkerboard): `ring-transparent.png`, `translucent-stripes.png`, `ring.webp`, `icon.ico`. **Fit vs 1:1:** `huge-4000x3000.png` and `tall-200x3000.png` are fitted, and scroll once zoomed in (a grid every 100 px); `tiny-16x16.png` and `one-pixel.png` show at 1:1, then zoom in. **Every format:** PNG, `photo-sized.jpg`, `UPPER-CASE.JPEG` (the extension's case), `photo-sized.gif`, `small.bmp`, ICO, WebP, ICNS. **Apple icons:** `icon.icns` (`iconutil`'s: eight sizes in the toolbar's menu); `icon-every-kind.icns` (every way one stores a picture: PNG, JPEG 2000, ARGB, packed RGB with a mask, 1, 4 and 8-bit color, and a dark icon inside); `broken.icns`. **Errors:** `broken.png` (a PNG's signature, then junk), `empty.png` (0 bytes) |
| `plists/` | Apple's property lists: `Info.plist` (XML) and `binary.plist` (the same values in the binary format: opens as XML, saves as binary, the status bar names the encoding); `broken.plist` (binary, cut short: the hex view) |
| `svg/` | SVG opens as XML with its picture beside it: `logo.svg` (a gradient, strokes), `diagram.svg` (text, opacity), `broken.svg` (an unclosed element) |
| `fonts/` | `Inter-Regular.ttf`, `Inter-Bold.ttf`; `InterVariable.ttf`, a variable font (weight 100 to 900, optical size 14 to 32: the toolbar's sliders; Inter 4.1's, downloaded, not made by `generate.py`, D-557); `Inter-Family.ttc`, a collection of three faces (Regular, Medium, Bold); `broken.ttf`. Inter is under the SIL Open Font License (`fonts/LICENSE.txt`), copied from `crates/oxide-render/fonts` |
| `archives/` | `sample.zip`, `sample.tar`, `sample.tar.gz`, `sample.tgz`: the same tree (folders five deep, an empty folder, a 293 KB entry, a name in three scripts). Zip's kin by extension: `app.jar`, `sample_pkg-1.0-py3-none-any.whl`, `book.epub`. `many-entries.zip` (1,000 files in 20 folders), `empty.zip`, `broken.zip`. Godot's packs, written by the engine (`godot` 4.8): `game.pck` (one file encrypted, one removed as a patch does), `encrypted-list.pck` (its list of files is encrypted: the line at the top says so, over the bytes) |
| `binary/` | The hex view: `every-byte.bin` (0x00 to 0xFF, four times), `mixed.dat` (a header, numbers, ASCII), `no-extension` (binary by its content), `over-4mib.bin` (4.25 MiB, over the view's 4 MiB limit). `actually-text.bin` is text, and should open in the text editor |

## Shaders (`shaders/`, D-552)

Hand-written, not made by `generate.py`. Each tries a format or a convention of the shader preview (D-552):

| File | What it tries |
|---|---|
| `plasma.wgsl` | A fragment shader on its own (OxIDE's vertex stage); `time` filled in; `speed`, `scale`, `tint` in the Uniforms panel |
| `wave.wgsl` | Vertex and fragment in one file: the vertex stage moves the mesh (`mvp` filled in) |
| `uniforms.wgsl` | One of each kind of control: `f32`, `i32`, `u32`, `vec2f`, a colour (`vec3f` named `color`), `vec4f`; `mouse` filled in |
| `broken.wgsl` | A compile error, shown in the preview and the editor |
| `checker.frag` | GLSL 450 (Vulkan-style), fragment only |
| `lit.vert` + `lit.frag` | A vertex shader and its fragment shader, paired by name; two uniform blocks |
| `book-of-shaders.frag` | The Book of Shaders / WebGL style: `gl_FragColor`, loose `u_time`, `u_resolution`, `u_mouse` |
| `webgl.vert` + `webgl.frag` | WebGL's GLSL ES 1.0 (D-1121): an `attribute`, a `varying`, a `sampler2D` read with `texture2D` in a loop that `break`s, `u_res` and `u_dpr` filled in, and a switch (`#ifdef GRAIN`) |
| `three.vert` + `three.frag` | Three.js's `ShaderMaterial` style (D-1121): `position`, `normal`, `uv`, `projectionMatrix`, `modelViewMatrix` and `normalMatrix` used without being declared |
| `rings.metal` | Metal, a fragment function on its own (macOS) |
| `twist.metal` | Metal, a vertex and a fragment function (macOS) |

Not covered: an OpenType font with CFF outlines (`.otf`); the only fonts in the repo are TrueType.
