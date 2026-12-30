/**
 * The feature art's surface, drawn on the screen's own pixels: the colour
 * field with a fine grain and a drafting grid over it.
 *
 * The art's images are smooth colour fields (scripts/art.sh); the grain and
 * the grid are drawn over them here, at the canvas's device pixels, since
 * lines a pixel wide baked into an image blur or break into moiré when it's
 * scaled. The grid's lines are 24 CSS px apart, a small cross where every
 * fourth meet; both lighten what's under them, more where it's bright.
 *
 * The fields were designed under a halftone, whose dots push each channel's
 * brights up and its darks down. That colour is kept as a tone curve: the
 * dots' coverage, about π·(v^1.125)² of the screen, mixed in at half the
 * halftone's strength (the eye blends fine dots; the whole curve, without
 * their dark gaps, looks too bright). On sRGB values, as oxide-mesh's
 * effects are.
 *
 * One WebGL context, made on first use, draws every panel: each is drawn
 * there and copied to the panel's own 2D canvas, so the page holds no more
 * contexts than one, however many panels it has. The shaders are in
 * src/shaders/art-grid.
 */

import FRAGMENT from '../shaders/art-grid/art.frag';
import VERTEX from '../shaders/art-grid/art.vert';

/** How much of the halftone's tone curve: half its blending (0.9). */
const TONE = 0.45;

interface Renderer {
  gl: WebGLRenderingContext;
  uniforms: Record<string, WebGLUniformLocation | null>;
  textures: WeakMap<HTMLImageElement, WebGLTexture>;
}

let renderer: Renderer | null | undefined;

function compile(gl: WebGLRenderingContext, type: number, source: string): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    console.warn('art:', gl.getShaderInfoLog(shader));
    return null;
  }
  return shader;
}

/** The shared context, made once; null where WebGL isn't to be had. */
function getRenderer(): Renderer | null {
  if (renderer !== undefined) return renderer;
  renderer = null;
  const canvas = document.createElement('canvas');
  const gl = canvas.getContext('webgl', {
    antialias: false,
    premultipliedAlpha: false,
    preserveDrawingBuffer: true,
  });
  if (!gl) return null;
  const vs = compile(gl, gl.VERTEX_SHADER, VERTEX);
  const fs = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT);
  const program = gl.createProgram();
  if (!vs || !fs || !program) return null;
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
  gl.useProgram(program);

  // One triangle over the whole canvas.
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const pos = gl.getAttribLocation(program, 'a_pos');
  gl.enableVertexAttribArray(pos);
  gl.vertexAttribPointer(pos, 2, gl.FLOAT, false, 0, 0);

  const uniforms: Renderer['uniforms'] = {};
  for (const name of ['u_img', 'u_cover', 'u_offset', 'u_dpr', 'u_tone']) {
    uniforms[name] = gl.getUniformLocation(program, name);
  }
  canvas.addEventListener('webglcontextlost', () => {
    renderer = undefined;
  });
  renderer = { gl, uniforms, textures: new WeakMap() };
  return renderer;
}

function texture(r: Renderer, img: HTMLImageElement): WebGLTexture | null {
  const { gl } = r;
  let tex = r.textures.get(img);
  if (tex) {
    gl.bindTexture(gl.TEXTURE_2D, tex);
    return tex;
  }
  tex = gl.createTexture();
  if (!tex) return null;
  gl.bindTexture(gl.TEXTURE_2D, tex);
  // The sRGB values as they are: the tone curve works on them so.
  gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  r.textures.set(img, tex);
  return tex;
}

/**
 * Draws `img` (loaded), as `object-fit: cover` would fill the canvas's box,
 * toned, with its grain and grid, into `out` at the screen's pixels. False
 * where it can't be drawn (no WebGL): the image stays as it is.
 */
export function drawArt(out: HTMLCanvasElement, img: HTMLImageElement): boolean {
  const r = getRenderer();
  if (!r || !img.naturalWidth) return false;
  const box = out.getBoundingClientRect();
  if (box.width === 0 || box.height === 0) return false;
  const dpr = window.devicePixelRatio || 1;
  const w = Math.round(box.width * dpr);
  const h = Math.round(box.height * dpr);

  // The picture as cover scales it, and the canvas's crop of it.
  const scale = Math.max(w / img.naturalWidth, h / img.naturalHeight);
  const coverW = img.naturalWidth * scale;
  const coverH = img.naturalHeight * scale;

  const { gl, uniforms: u } = r;
  if (!texture(r, img)) return false;
  gl.canvas.width = w;
  gl.canvas.height = h;
  gl.viewport(0, 0, w, h);
  gl.uniform1i(u.u_img, 0);
  gl.uniform2f(u.u_cover, coverW, coverH);
  gl.uniform2f(u.u_offset, (coverW - w) / 2, (coverH - h) / 2);
  gl.uniform1f(u.u_dpr, dpr);
  gl.uniform1f(u.u_tone, TONE);
  gl.drawArrays(gl.TRIANGLES, 0, 3);

  out.width = w;
  out.height = h;
  const ctx = out.getContext('2d');
  if (!ctx) return false;
  ctx.drawImage(gl.canvas as HTMLCanvasElement, 0, 0);
  return true;
}
