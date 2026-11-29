# Shader preview: work plan (D-552)

A shader file gets a live preview beside its editor, as Markdown's does (PLAN.md §2.16, "Shader previews"): the shader drawn on a 2D plane or a sphere (a model later), its uniforms found and editable in a panel under the picture, recompiled after each pause in typing, its errors in the editor.

## Chris's choices (D-552)

- **Vertex + fragment shaders** (not the GPU's task/mesh stage). A file with only a fragment stage gets OxIDE's vertex stage.
- **Formats:**
  - WGSL;
  - GLSL 450 (Vulkan-style), which naga reads;
  - the Book of Shaders / WebGL style (GLSL ES: `gl_FragColor`, loose `uniform`s, no `#version`), rewritten into GLSL 450 by OxIDE;
  - Metal, compiled by macOS's own Metal, on macOS only.
  - HLSL isn't previewed. It needs a C++ compiler, which would need a decision first.
- **Uniform values stay in the preview.** They'll be remembered per file in the project's state folder (S6), and the shader's text never changes.

## Conventions the preview defines

- **The mesh's attributes:** location 0 is the position (`vec3`), 1 the normal (`vec3`), 2 the texture coordinates (`vec2`). Metal: `[[attribute(0..2)]]`, the mesh in buffer 30.
- **OxIDE's vertex stage** (for a fragment shader on its own) hands the fragment stage the clip position, `uv` at location 0 and the normal at 1. It uses bind group 3, so a shader's own uniforms use groups 0 to 2. Metal: `[[user(locn0)]]`, `[[user(locn1)]]`.
- **Built-in uniforms,** filled in by their names (case and a `u_`/`i` prefix aside) wherever a shader declares them:
  - `time` (seconds, `f32`);
  - `resolution` (the picture in pixels, `vec2`);
  - `mouse` (pixels, `vec2`, or `vec4` with the button);
  - `frame`;
  - the matrices `mvp`, `model`, `view` and `projection`.
- **Every other uniform** is the user's, in the panel. It starts at 1 in every component (a matrix at identity).
- **A vertex shader and its fragment shader** in two files are paired by name (`lit.vert` with `lit.frag`).

## Where things live (the language boundary, D-070)

- **`oxide-render` (platform):** `ShaderPreview`, an off-screen renderer on its own wgpu device and thread. It takes WGSL (a vertex module or OxIDE's, and a fragment module) and a generic description of the uniform buffers (group, binding, size, fields by name, offset and kind). It draws the plane or the sphere into a texture, reads it back into a `Surface`, and calls a wake. It names no shading language beyond WGSL, which is wgpu's own.
- **`oxide-workbench` (platform):** a preview kind beside Markup and Table in the Editor and Preview pane. A language contributes `ShaderPreviewContribution { extensions, prepare }`, which turns the text (and its pair) into WGSL plus the uniform description, or diagnostics. The pane has the picture with its controls (Plane / Sphere, Play / Pause, Restart) over a vertical split, with the Uniforms panel at the bottom. A second diagnostics source, beside plugins' `inspected`, carries the compiler's errors.
- **`oxide-lang-shaders` (the language):**
  - WGSL is checked by naga.
  - GLSL 450 is read by naga and written out as WGSL.
  - The Book of Shaders style is rewritten, then read the same way.
  - Uniforms are reflected from naga's module and its layouter.
  - Metal: its uniforms are read from its source (the struct at `[[buffer(n)]]`). It's compiled by the platform's Metal path.

## Chunks

| # | Chunk | Contents |
|---|---|---|
| S1 | Fixtures | `fixtures/viewers/shaders`, covering each format and convention: `plasma.wgsl` (fragment only), `wave.wgsl` (vertex + fragment), `uniforms.wgsl` (each kind of control), `broken.wgsl`, `checker.frag` (GLSL 450), `lit.vert` + `lit.frag` (a pair), `book-of-shaders.frag`, `rings.metal`, `twist.metal`. A test compiles the WGSL and GLSL ones with naga |
| S2 | The renderer | `oxide-render::shader_preview`: its device and thread, the plane (a subdivided grid) and the UV sphere, OxIDE's vertex stage, pipelines from WGSL with compile errors caught, uniform buffers written by field, render and read back into a `Surface`, animation only while `time` is used (none otherwise: idle stays at 0 %). Tests render a known shader and check pixels |
| S3 | The language side | `oxide-lang-shaders::preview`: WGSL and GLSL 450 to WGSL, the Book of Shaders rewrite, pairing, uniform reflection, naga's errors as positions. Tests on every fixture |
| S4 | The pane | The contribution, the Editor and Preview pane's shader kind, its toolbar, the Uniforms panel (a row per uniform: a number field you can drag to scrub for floats and integers, a field per component for vectors, a colour swatch for `color`/`colour`/`tint` vectors), the built-ins fed, the mouse from the picture, the sphere turned by dragging, the values remembered, errors in the editor and Problems, recompiling 300 ms after typing stops. The docs page. Snapshots of each fixture |
| S5 | Metal (done, D-556) | Through wgpu's shader passthrough on macOS (`Program::native`), not a renderer of its own: the same meshes, pipeline and read-back. The language side reads the entry points and the `[[buffer(n)]]` structs with Metal's layout, fills skipped slots, and adds OxIDE's MSL vertex function when there's none. Metal's own errors come through the Metal API, placed on their lines. Elsewhere the preview says it needs a Mac |
| S6 | Polish | Uniform values remembered per file in the project's state folder (S4 keeps them while the file's open). A model from the project (OBJ) later, as PLAN.md has it. Whatever the snapshots show |

## Verification, each chunk

- fmt, clippy (zero warnings), all tests, `profile_boundary` (no shading language named in platform crates beyond wgpu's WGSL).
- Snapshots of the fixtures from S4 on.
- `OXIDE_TRACE_STALLS=1` with an animated shader showing: no UI stalls, and the frame cost measured.
- Idle: a still shader (no `time`) renders once and costs nothing after.
