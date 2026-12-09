---
id: shader-preview
title: Shader previews
group: Languages
order: 96
summary: Shaders drawn live beside their editors on a plane or a sphere: WGSL, GLSL 450, WebGL's and Three.js's GLSL ES, the Book of Shaders style and Metal, their uniforms, textures and switches editable under the picture, and how the preview fills in time, resolution, the mouse and the matrices.
icon: plasma.wgsl
---
A shader file opens with its preview beside it, as Markdown does: the shader drawn live on a plane or a sphere, with its uniforms editable under the picture. The menu at the tab's top right shows the editor, the preview, or both. See [File previews](doc:file-previews) for the other kinds.

![A WGSL plasma shader beside its live preview, switched from the plane to the sphere, then sped up from its Uniforms panel](screenshot:shader-preview)

## What's drawn

| File | How |
|---|---|
| `.wgsl` | WGSL, as it is: its `@fragment` function, and its `@vertex` function if it has one |
| `.frag`, `.fs`, `.vert`, `.vs`, `.glsl` | GLSL 450 (Vulkan-style: `#version 450`, `layout(location = …)`, uniform blocks). A vertex shader is drawn with its fragment shader of the same name beside it (`lit.vert` with `lit.frag`); either file opens both |
| A `.frag` or `.vert` with no `#version` (or `#version 100`) | WebGL's GLSL ES 1.0, as the Book of Shaders and Three.js write it: loose `uniform`s, `attribute`, `varying`, `gl_FragColor`, `texture2D`, and `gl_FragCoord` measured from the bottom, as in a browser. See [WebGL and Three.js](#webgl-and-threejs) |
| `.metal` | Metal, compiled by macOS's own Metal compiler; drawn on macOS only |

**Metal:** the first `fragment` function is drawn, with the `vertex` function if there is one. The uniforms are the structs the functions take as `constant T &name [[buffer(n)]]`. A vertex function gets the mesh's attributes at `[[attribute(0)]]` (position), `(1)` (normal) and `(2)` (texture coordinates). A fragment function on its own gets the preview's vertex function, which hands it `uv` as `[[user(locn0)]]` and the normal as `[[user(locn1)]]`. Metal's own error messages are shown on their lines.

A fragment shader on its own gets the preview's vertex stage. That stage hands it the texture coordinates at location 0 (a `vec2`, 0 to 1 from the top left; from the bottom left in GLSL ES), the normal at location 1 and a color at 2 (a gradient across the mesh). It uses bind group 3, so the shader's own uniforms go in groups 0 to 2. A vertex shader gets the mesh's position at location 0, its normal at 1, its texture coordinates at 2 and its color at 3. A vertex shader with no fragment shader beside it is drawn flat, with a grid, so you see where it puts the mesh.

## WebGL and Three.js

GLSL ES 1.0, WebGL's shading language, is turned into GLSL 450 before it's drawn, each of its lines where it was, so errors land on them:

- **Uniforms:** every loose `uniform` of a pair's two shaders goes in the Uniforms panel (or is filled in, by name).
- **Attributes** are matched to the mesh's by name: a position (`position`, `a_pos`, `aVertexPosition`), a normal (`normal`, `a_normal`), texture coordinates (`uv`, `a_texcoord`) and a color (`color`, `a_color`). Any other attribute is an error naming these.
- **Varyings** are matched by name between a pair's shaders. A fragment shader on its own can read `uv`, `normal` and `color` (`vUv`, `v_normal`, `v_color`) from the preview's vertex stage.
- **Three.js's built-ins:** a shader written for Three.js's `ShaderMaterial` uses `position`, `normal`, `uv`, `projectionMatrix`, `modelViewMatrix`, `modelMatrix`, `viewMatrix`, `normalMatrix` and `cameraPosition` without declaring them, since Three.js adds them. The preview declares and fills them in too.
- **Textures:** a `sampler2D` is a texture (see [Textures](#textures)); `texture2D` and `texture2DLod` read it. Cube textures aren't drawn.
- **`gl_FragCoord`** is measured from the bottom, and texture coordinates run up, as in a browser.

GLSL ES 3.0 (`#version 300 es`) isn't rewritten: write it as GLSL 450, or as GLSL ES 1.0.

## The toolbar

- **Square** (the default) draws the shader on a square plane, as large as fits and centered, so `resolution` is the same both ways. **Fill** stretches the plane to fill the picture. **Sphere** draws it on a sphere: drag over the picture to turn it.
- **Pause** stops the clock (the button becomes **Play**); **Restart** sets it back to 0.
- When the preview is too narrow for the whole toolbar, Square, Fill and Sphere are hidden first, then Pause and Restart, rather than overlapping.

The picture is drawn with four samples a pixel, so the sphere's outline and other edges are smooth.

## Uniforms

The preview fills in these uniforms wherever the shader declares them, by name (case, underscores and a `u_`, `u` or `i` prefix aside, so `time`, `u_time`, `uTime` and `iTime` are all the time):

| Name | What |
|---|---|
| `time` | Seconds since the preview started (or was restarted) |
| `resolution` | The picture's size in pixels |
| `mouse` | The pointer over the picture in pixels (and, in a `vec3` or `vec4`, 1 while a button's down) |
| `frame` | Frames drawn |
| `pixelRatio`, `dpr` | Device pixels per point: 2 on a Retina screen |
| `mvp`, `model`, `view`, `projection`, `modelView` | The mesh's matrices: model-view-projection, then each part, and model-view |
| `normalMatrix` | The model-view's rotation, for normals (a `mat3`) |
| `cameraPosition` | Where the camera is |

`resolution` also answers to `res` (`u_res`), and the matrices to their names with `Matrix` after them (`projectionMatrix`), as Three.js has them.

Every other uniform has a row in the **Uniforms** panel under the picture:

- **Numbers:** type a number in a field, click the up or down chevron at its right end to step it, or drag up or down along the chevrons to scrub it (hold Shift for finer steps). ↑ and ↓ step it too. Integers move by whole numbers, and a color's numbers stay between 0 and 1.
- **Colors:** a uniform named like a color (`color`, `colour`, `tint`, `albedo`) shows a swatch; click it for a color picker (a square and hue and alpha strips, and the color as HEX, RGB, HSL, OKLCH or Oklab).
- **Starting values:** each number starts at 1, and a matrix at the identity.
- **Reset** puts them all back, with the textures' pictures and the switches.

## Textures

A texture the shader samples (a `texture_2d<f32>` in WGSL, a `sampler2D` in GLSL) has a row with the picture it shows: the preview's sample picture (a gradient with soft light and dark patches and a grid with dots, so blurs, refraction and tone all show) until you click **Choose Image…** and pick a PNG, JPEG, GIF, WebP or BMP. A picture larger than 4,096 pixels is scaled down to that. Each texture is sampled smoothly and clamped at its edges, with its top row at `v` = 0, as WebGL uploads pictures by default. In Metal, a texture is a `texture2d<float> name [[texture(n)]]` parameter and its sampler a `sampler name [[sampler(n)]]` (or one of the shader's own `constexpr sampler`s).

## Switches

A name the shader tests with `#ifdef`, `#ifndef` or `defined(…)` and doesn't `#define` itself (`#ifdef FINAL`) has a checkbox in the panel. Checking it compiles the shader again with `#define FINAL 1` before its own lines, as a program would set it (Three.js's `defines`). It works in GLSL and Metal; WGSL has no preprocessor.

Values stay while the file is open, through every recompile; the shader's text never changes.

## Errors

The shader compiles again 300 ms after you stop typing. If it has errors, they're underlined in the editor and listed in the Problems window, and the first is shown over the picture. The last version that compiled keeps drawing, dimmed, until the errors are fixed.

## How much it costs

The preview draws on the graphics card on a thread of its own, so a slow shader doesn't slow the editor. A shader that doesn't read `time` or `frame` is drawn once, and again only when something it's drawn with changes (a uniform, the mesh, the pointer, the picture's size). An animated one is drawn once per screen frame while it plays and is shown.
