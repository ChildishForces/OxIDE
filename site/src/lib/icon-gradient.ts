/**
 * OxIDE 0.2's icon gradient, as `../oxide-brand` makes it: the release's
 * mesh spec (`releases/0.2.toml`), and the parts of `oxide-mesh` that turn
 * it into colour (its Coons patches, LCh blending, colour correction and
 * ColorFlow's looping animation), ported so the home page's background
 * moves the way the icon's gradient does. When a release brings a new
 * gradient, replace SPEC with its values; BACKGROUND recolours it for the
 * page.
 */

type Vec2 = [number, number];
type Rgb = [number, number, number];

interface Point {
  pos: Vec2;
  color: string;
  left: Vec2;
  right: Vec2;
  up: Vec2;
  down: Vec2;
}

/**
 * `releases/0.2.toml` (interpolation "lch"). Of its effects, the glass is
 * ported (MeshGradient draws it); the progressive blur and film grain are
 * the page's own blur, bottom fade and grain.
 */
export const SPEC = {
  cols: 3,
  rows: 3,
  /** Glass Distortion, strips. Pixel lengths are at oxide-mesh's 600 px reference side. */
  glass: {
    cells: 10,
    distortion: 131,
    angle: 24,
    aberration: 1.98,
    ior: 2.12,
    fresnel: 0.84,
    frost: 0.87,
  },
  correction: { exposure: 1.12, contrast: 0.29, hue: 4, saturation: 0.05, lightness: -0.08 },
  animation: {
    fixEdges: true,
    pointMovement: 0.57,
    handleMovement: 0.73,
    colorSaturation: 0.44,
    duration: 3,
    randomness: 0.5,
    seed: 0,
  },
  points: [
    { pos: [0, 0], color: '#393b40', left: [0, 0], right: [0.1667, 0], up: [0, 0], down: [0, 0.1667] },
    { pos: [0.5, 0], color: '#141517', left: [-0.1667, 0], right: [0.1667, 0], up: [0, 0], down: [0, 0.1667] },
    { pos: [1, 0], color: '#cc7832', left: [-0.1667, 0], right: [0, 0], up: [0, 0], down: [0, 0.1667] },
    { pos: [0, 0.5], color: '#868a91', left: [0, 0], right: [0.1667, 0], up: [0, -0.1667], down: [0, 0.1667] },
    {
      pos: [0.4176, 0.4807],
      color: '#cc7832',
      left: [-0.1294, -0.0413],
      right: [0.1294, 0.0413],
      up: [0.0413, -0.1294],
      down: [-0.0413, 0.1294],
    },
    { pos: [1, 0.5], color: '#868a91', left: [-0.1667, 0], right: [0, 0], up: [0, -0.1667], down: [0, 0.1667] },
    { pos: [0, 1], color: '#1b1c1e', left: [0, 0], right: [0.1667, 0], up: [0, -0.1667], down: [0, 0] },
    { pos: [0.5, 1], color: '#323232', left: [-0.1667, 0], right: [0.1667, 0], up: [0, -0.1667], down: [0, 0] },
    { pos: [1, 1], color: '#cc7832', left: [-0.1667, 0], right: [0, 0], up: [0, -0.1667], down: [0, 0] },
  ] as Point[],
};

/**
 * The home page's background: the icon's mesh, motion and glass, in the
 * page's own dark neutrals (global.css's `--color-ox-*`) instead of the
 * icon's colours, with no colour correction. Colour only breaks through in
 * flashes: glows of blue and yellow that drift across the canvas, each on
 * its own slow path, swelling in and fading out on its own period. The
 * periods are all different primes of seconds, so the flashes keep meeting
 * in new combinations rather than repeating a loop.
 */
export const BACKGROUND = {
  /**
   * The spec's nine points, row by row: the icon's light and dark kept, as
   * the page's darks, from near-black to ox-fill (a step below the app's). The range matters: the
   * glass's strip edges are only as sharp as the picture is varied, so a
   * narrow range of darks reads as blur.
   */
  colors: [
    '#26282b', '#08090a', '#313338',
    '#313338', '#242528', '#313338',
    '#08090a', '#121314', '#2b2d31',
  ],
  /**
   * The glass's frost and dispersion, far lighter than the spec's 0.87 and
   * 1.98: scaled to a page-sized canvas, those are about 30 px of blur and a
   * 100–200 px smear through every flute, where on the icon they're a few.
   */
  frost: 0.12,
  aberration: 0.3,
  /**
   * No fresnel glow (the spec's is 0.84): at page size its brightening
   * spreads into a soft halo either side of every strip edge.
   */
  fresnel: 0,
  /** The icon's saturation swing, quieter: the darks only breathe a little cooler. */
  saturation: 0.15,
  /**
   * Each flash: its colour; how far it goes toward it at its peak
   * (`strength`); its size (`radius`, in canvas heights); how often it
   * swells (`every`, seconds); how long its path takes across and down
   * (`path`, seconds); and where in all those it starts (`start`, 0..1).
   */
  flashes: [
    { color: '#3574f0', strength: 0.75, radius: 0.48, every: 23, path: [41, 53], start: 0 }, // OxIDE's blue
    { color: '#6c9df8', strength: 0.55, radius: 0.33, every: 17, path: [37, 29], start: 0.3 }, // its link blue, paler
    { color: '#4f63d8', strength: 0.6, radius: 0.42, every: 31, path: [47, 59], start: 0.6 }, // toward indigo
    { color: '#e8b94a', strength: 0.65, radius: 0.42, every: 19, path: [43, 31], start: 0.15 }, // the icon's yellow
    { color: '#d48a34', strength: 0.5, radius: 0.36, every: 29, path: [53, 41], start: 0.5 }, // amber, toward its copper
    { color: '#f0d27a', strength: 0.45, radius: 0.27, every: 13, path: [29, 37], start: 0.8 }, // pale gold
  ],
};

/** How sharp a flash is: higher, briefer (the swell is a sine raised to this). */
const FLASH_SHARPNESS = 3;

// ── Colour (oxide-mesh's color.rs, blend.rs) ───────────────────────────

/** `#rrggbb` → sRGB-encoded 0..1. */
export function hex(h: string): Rgb {
  const n = parseInt(h.slice(1), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

const toLinear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const toSrgb = (v: number) => {
  v = Math.min(1, Math.max(0, v));
  return v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055;
};
const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

const [XN, YN, ZN] = [0.95047, 1, 1.08883];
const labF = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
const labFInv = (t: number) => (t * t * t > 0.008856 ? t * t * t : (t - 16 / 116) / 7.787);

function srgbToLab([r0, g0, b0]: Rgb): Rgb {
  const [r, g, b] = [toLinear(r0), toLinear(g0), toLinear(b0)];
  const x = 0.4124564 * r + 0.3575761 * g + 0.1804375 * b;
  const y = 0.2126729 * r + 0.7151522 * g + 0.072175 * b;
  const z = 0.0193339 * r + 0.119192 * g + 0.9503041 * b;
  const [fx, fy, fz] = [labF(x / XN), labF(y / YN), labF(z / ZN)];
  return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
}

function labToSrgb([l, a, bb]: Rgb): Rgb {
  const fy = (l + 16) / 116;
  const [x, y, z] = [labFInv(fy + a / 500) * XN, labFInv(fy) * YN, labFInv(fy - bb / 200) * ZN];
  return [
    toSrgb(3.2404542 * x - 1.5371385 * y - 0.4985314 * z),
    toSrgb(-0.969266 * x + 1.8760108 * y + 0.041556 * z),
    toSrgb(0.0556434 * x - 0.2040259 * y + 1.0572252 * z),
  ];
}

/** A colour ready for LCh blending: L, chroma, and chroma-weighted hue (a, b). */
type Prepared = [number, number, number, number];

function prepare(c: Rgb): Prepared {
  const [l, a, b] = srgbToLab(c);
  return [l, Math.hypot(a, b), a, b];
}

/** Four prepared colours blended with weights `w` (summing to 1), in LCh. */
function blend(c: Prepared[], w: number[]): Rgb {
  let [l, ch, ca, cb] = [0, 0, 0, 0];
  for (let k = 0; k < 4; k++) {
    l += c[k][0] * w[k];
    ch += c[k][1] * w[k];
    ca += c[k][2] * w[k];
    cb += c[k][3] * w[k];
  }
  const h = Math.hypot(ca, cb) < 1e-4 ? 0 : Math.atan2(cb, ca);
  return labToSrgb([l, ch * Math.cos(h), ch * Math.sin(h)]).map(clamp01) as Rgb;
}

function rgbToHsl([r, g, b]: Rgb): Rgb {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max - min < 1e-6) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h / 6, s, l];
}

function hslToRgb([h, s, l]: Rgb): Rgb {
  if (s <= 0) return [l, l, l];
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const ch = (t: number) => {
    t = ((t % 1) + 1) % 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 0.5) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  };
  return [ch(h + 1 / 3), ch(h), ch(h - 1 / 3)];
}

/** Hue turned (in turns), saturation and lightness shifted, clamped. */
function shiftHsl(c: Rgb, dh: number, ds: number, dl: number): Rgb {
  const [h, s, l] = rgbToHsl(c);
  return hslToRgb([(((h + dh) % 1) + 1) % 1, clamp01(s + ds), clamp01(l + dl)]);
}

/** The spec's Color Correction: exposure (stops), contrast about mid-grey, then HSL. */
function correct(c: Rgb): Rgb {
  const { exposure, contrast, hue, saturation, lightness } = SPEC.correction;
  const gain = 2 ** exposure;
  const exposed = c.map((v) => clamp01((v * gain - 0.5) * (1 + contrast) + 0.5)) as Rgb;
  return shiftHsl(exposed, hue / 360, saturation, lightness);
}

// ── Animation (oxide-mesh's animation.rs) ──────────────────────────────

/**
 * The spec's points at `phase` (0..1 around the loop): each point, its
 * handles and its saturation swing on a sine keyed to its index. With
 * fixed edges only the inner points move. `pull` drags the inner points
 * toward a canvas position (0..1, y down) by that fraction. `look` swaps
 * the icon's colours for another palette (BACKGROUND) and its saturation
 * swing (its flashes are painted afterwards, by `flash`).
 */
export function animate(
  phase: number,
  pull?: { at: Vec2; by: number },
  look?: typeof BACKGROUND,
): Array<Point & { rgb: Rgb }> {
  const { cols, rows, points, animation: a } = SPEC;
  const tau = Math.PI * 2;
  const step = 0.3 + 1.5 * a.randomness;
  const wave = (i: number, phi: number) => Math.sin(a.seed + i * step + tau * phi + tau * phase);
  const sx = Math.abs(points[1].pos[0] - points[0].pos[0]);
  const sy = Math.abs(points[cols].pos[1] - points[0].pos[1]);
  const ampP = a.pointMovement * 0.8 * Math.min(sx, sy);
  const ampH = a.handleMovement * 0.5 * Math.min(1 / (cols - 1), 1 / (rows - 1));
  return points.map((p, i) => {
    const [c, r] = [i % cols, Math.floor(i / cols)];
    const edge = c === 0 || r === 0 || c === cols - 1 || r === rows - 1;
    const out = { ...p, pos: [...p.pos] as Vec2, rgb: hex(look ? look.colors[i] : p.color) };
    if (!(a.fixEdges && edge)) {
      out.pos = [p.pos[0] + wave(i, 0) * ampP, p.pos[1] + wave(i, 0.33) * ampP];
      if (pull) {
        out.pos[0] += (pull.at[0] - out.pos[0]) * pull.by;
        out.pos[1] += (pull.at[1] - out.pos[1]) * pull.by;
      }
      const [k, g] = [wave(i, 0.5) * ampH, wave(i, 0.83) * ampH];
      out.left = [p.left[0] + k, p.left[1] + g];
      out.right = [p.right[0] - k, p.right[1] - g];
      out.up = [p.up[0] + g, p.up[1] + k];
      out.down = [p.down[0] - g, p.down[1] - k];
    }
    out.rgb = shiftHsl(out.rgb, 0, (look ? look.saturation : a.colorSaturation) * wave(i, 0.66), 0);
    return out;
  });
}

// ── The mesh (oxide-mesh's mesh.rs) ────────────────────────────────────

const add = (a: Vec2, b: Vec2): Vec2 => [a[0] + b[0], a[1] + b[1]];

function bezier(p: Vec2[], t: number): Vec2 {
  const s = 1 - t;
  const [a, b, c, d] = [s * s * s, 3 * s * s * t, 3 * s * t * t, t * t * t];
  return [
    a * p[0][0] + b * p[1][0] + c * p[2][0] + d * p[3][0],
    a * p[0][1] + b * p[1][1] + c * p[2][1] + d * p[3][1],
  ];
}

/**
 * Samples the animated mesh into a lattice of `n` steps a patch: writes
 * each vertex's canvas position (x, y, 0; 0..1, y down) into `positions`
 * and its sRGB colour into `colors` (with the spec's colour correction
 * when `corrected`, as the icon has it). Vertices run row by row over the
 * whole grid, `(cols - 1) * n + 1` across.
 */
export function sample(
  points: ReturnType<typeof animate>,
  n: number,
  positions: Float32Array,
  colors: Float32Array,
  corrected = true,
): void {
  const { cols, rows } = SPEC;
  const across = (cols - 1) * n + 1;
  const down = (rows - 1) * n + 1;
  const pt = (c: number, r: number) => points[r * cols + c];
  const prepared = points.map((p) => prepare(p.rgb));
  for (let j = 0; j < down; j++) {
    const r = Math.min(Math.floor(j / n), rows - 2);
    const v = (j - r * n) / n;
    for (let i = 0; i < across; i++) {
      const c = Math.min(Math.floor(i / n), cols - 2);
      const u = (i - c * n) / n;
      const [tl, tr, bl, br] = [pt(c, r), pt(c + 1, r), pt(c, r + 1), pt(c + 1, r + 1)];
      // A cubic Coons patch: the four edge curves, less the corners' bilinear.
      const top = bezier([tl.pos, add(tl.pos, tl.right), add(tr.pos, tr.left), tr.pos], u);
      const bottom = bezier([bl.pos, add(bl.pos, bl.right), add(br.pos, br.left), br.pos], u);
      const left = bezier([tl.pos, add(tl.pos, tl.down), add(bl.pos, bl.up), bl.pos], v);
      const right = bezier([tr.pos, add(tr.pos, tr.down), add(br.pos, br.up), br.pos], v);
      const o = (j * across + i) * 3;
      for (let k = 0; k < 2; k++) {
        const b =
          (1 - u) * (1 - v) * tl.pos[k] + u * (1 - v) * tr.pos[k] + (1 - u) * v * bl.pos[k] + u * v * br.pos[k];
        positions[o + k] = (1 - v) * top[k] + v * bottom[k] + (1 - u) * left[k] + u * right[k] - b;
      }
      positions[o + 2] = 0;
      // Colour blends bilinearly in the patch's own (u, v), in LCh.
      const w = [(1 - u) * (1 - v), u * (1 - v), (1 - u) * v, u * v];
      const p = [r * cols + c, r * cols + c + 1, (r + 1) * cols + c, (r + 1) * cols + c + 1];
      const blended = blend(p.map((k) => prepared[k]), w);
      const rgb = corrected ? correct(blended) : blended;
      colors[o] = rgb[0];
      colors[o + 1] = rgb[1];
      colors[o + 2] = rgb[2];
    }
  }
}

/** The lattice's triangle indices, for `sample`'s vertex order. */
export function indices(n: number): Uint32Array {
  const across = (SPEC.cols - 1) * n + 1;
  const down = (SPEC.rows - 1) * n + 1;
  const out = new Uint32Array((across - 1) * (down - 1) * 6);
  let o = 0;
  for (let j = 0; j < down - 1; j++) {
    for (let i = 0; i < across - 1; i++) {
      const a = j * across + i;
      out.set([a, a + 1, a + across, a + 1, a + across + 1, a + across], o);
      o += 6;
    }
  }
  return out;
}

// ── The background's flashes ───────────────────────────────────────────

/**
 * Paints BACKGROUND's flashes over `sample`'s colours, at `seconds` into
 * the animation: each a round glow (on a canvas `aspect` wide for its
 * height) around where its path has reached, as strong as its swell.
 * Painted per vertex, so a flash moves smoothly rather than from point to
 * point. `fit` (≤ 1) is the part of the canvas's height the flashes are
 * sized and travel in: a taller canvas keeps them as they'd be on a shorter.
 */
export function flash(
  positions: Float32Array,
  colors: Float32Array,
  seconds: number,
  aspect: number,
  fit = 1,
): void {
  const tau = Math.PI * 2;
  const live = BACKGROUND.flashes
    .map((f) => {
      const swell = Math.max(0, Math.sin(tau * (seconds / f.every + f.start))) ** FLASH_SHARPNESS;
      return {
        at: [
          0.5 + 0.42 * Math.sin(tau * (seconds / f.path[0] + f.start)),
          (0.45 + 0.35 * Math.sin(tau * (seconds / f.path[1] + f.start * 1.7))) * fit,
        ],
        peak: f.strength * swell,
        reach: 1 / (f.radius * fit) ** 2,
        rgb: hex(f.color),
      };
    })
    .filter((f) => f.peak > 0.002);
  if (live.length === 0) return;
  for (let o = 0; o < positions.length; o += 3) {
    for (const f of live) {
      const dx = (positions[o] - f.at[0]) * aspect;
      const dy = positions[o + 1] - f.at[1];
      const t = f.peak * Math.exp(-(dx * dx + dy * dy) * f.reach);
      for (let k = 0; k < 3; k++) colors[o + k] += (f.rgb[k] - colors[o + k]) * t;
    }
  }
}
