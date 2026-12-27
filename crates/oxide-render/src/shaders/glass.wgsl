// A piece of glass (`scene::Glass`, D-1798329864): what's under it frosted and tinted,
// its edge lit by the colours around it. No refraction: nothing under it is
// displaced.
//
// Three passes: `fs_shrink` shrinks a copy of what's under the glass's
// bounds grown by its reach (so the colours just outside it can be read),
// `fs_frost` blurs that into a texture half its size again, a texel for
// every `params.w` px, and `fs_main` draws the glass from it. `src` is what
// the pass before made.
// All colours here are premultiplied until they're named otherwise.

struct Globals {
    viewport: vec2<f32>, // physical px
    scale: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> globals: Globals;

@group(1) @binding(0) var src: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct GlassIn {
    @location(0) bounds: vec4<f32>,    // logical px: the glass
    @location(1) area: vec4<f32>,      // physical px: what `src` holds
    @location(2) clip: vec4<f32>,      // logical px
    @location(3) tint: vec4<f32>,      // straight alpha
    @location(4) highlight: vec4<f32>, // straight alpha
    @location(5) outline: vec4<f32>,   // straight alpha
    @location(6) params: vec4<f32>,    // corner radius, reach (logical px), strength, px per texel of the blur
    @location(7) light: vec4<f32>,     // the way to the light, how lit up the rim is, _
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>, // physical px from the glass's centre
    @location(1) half_size: vec2<f32>,
    @location(2) @interpolate(flat) area: vec4<f32>,
    @location(3) @interpolate(flat) clip: vec4<f32>, // physical px x0,y0,x1,y1
    @location(4) @interpolate(flat) tint: vec4<f32>,
    @location(5) @interpolate(flat) highlight: vec4<f32>,
    @location(6) @interpolate(flat) outline: vec4<f32>,
    @location(7) @interpolate(flat) params: vec4<f32>, // as given, lengths in physical px
    @location(8) @interpolate(flat) light: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, g: GlassIn) -> VsOut {
    let s = globals.scale;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    // A pixel wider all round, for the edge's anti-aliasing while it's
    // between pixels (growing).
    let pos = (g.bounds.xy + corner * g.bounds.zw) * s + (corner * 2.0 - 1.0);
    var out: VsOut;
    let ndc = pos / globals.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.half_size = g.bounds.zw * s * 0.5;
    out.local = pos - (g.bounds.xy * s + out.half_size);
    out.area = g.area;
    out.clip = vec4<f32>(g.clip.xy * s, (g.clip.xy + g.clip.zw) * s);
    out.tint = g.tint;
    out.highlight = g.highlight;
    out.outline = g.outline;
    out.params = vec4<f32>(g.params.x * s, g.params.y * s, g.params.z, g.params.w);
    out.light = g.light;
    return out;
}

struct FrostOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) texel: f32,
};

@vertex
fn vs_frost(@builtin(vertex_index) vi: u32, g: GlassIn) -> FrostOut {
    // One triangle covering the target.
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: FrostOut;
    out.position = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.texel = g.params.w;
    return out;
}

// The copy at half `params.w` px a texel: each the mean of the pixels it
// covers, by four bilinear taps.
@fragment
fn fs_shrink(in: FrostOut) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(src, 0));
    let half = in.texel * 0.5;
    let at = in.position.xy * half;
    let h = half * 0.25;
    var c = textureSampleLevel(src, samp, (at + vec2<f32>(-h, -h)) / size, 0.0);
    c += textureSampleLevel(src, samp, (at + vec2<f32>(h, -h)) / size, 0.0);
    c += textureSampleLevel(src, samp, (at + vec2<f32>(-h, h)) / size, 0.0);
    c += textureSampleLevel(src, samp, (at + vec2<f32>(h, h)) / size, 0.0);
    return c / 4.0;
}

// A Gaussian of the shrunk copy, sigma 3 of its texels, out to 8: taps
// between texels, each the mean of four. Two passes and few texels: far
// cheaper than a pyramid, whose every level is a pass.
@fragment
fn fs_frost(in: FrostOut) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(src, 0));
    let at = in.position.xy * 2.0;
    // exp(-d * d / 18) for d = 1, 3, 5, 7, to sum to a half.
    let weights = vec4<f32>(0.253259, 0.162385, 0.066758, 0.017597);
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < 8; j++) {
        for (var i = 0; i < 8; i++) {
            let o = vec2<f32>(f32(i), f32(j)) * 2.0 - 7.0;
            let w = weights[(i32(abs(o.x)) - 1) / 2] * weights[(i32(abs(o.y)) - 1) / 2];
            sum += w * textureSampleLevel(src, samp, (at + o) / size, 0.0);
        }
    }
    return sum;
}

// The blur at `p` (physical px in the target), by four taps `spread`
// texels off it: no blocks show, and it's softer the wider they are.
fn blurred(p: vec2<f32>, area: vec4<f32>, texel: f32, spread: f32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(src, 0));
    let uv = (p - area.xy) / (size * texel);
    let h = spread / size;
    var c = textureSampleLevel(src, samp, uv + vec2<f32>(-h.x, -h.y), 0.0);
    c += textureSampleLevel(src, samp, uv + vec2<f32>(h.x, -h.y), 0.0);
    c += textureSampleLevel(src, samp, uv + vec2<f32>(-h.x, h.y), 0.0);
    c += textureSampleLevel(src, samp, uv + vec2<f32>(h.x, h.y), 0.0);
    return c / 4.0;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// `top` (straight alpha, times `a`) over premultiplied `c`.
fn over(c: vec4<f32>, top: vec4<f32>, a: f32) -> vec4<f32> {
    let k = top.a * a;
    return vec4<f32>(top.rgb * k, k) + c * (1.0 - k);
}

// How much of the highlight the rim shows where no light falls on it: a
// faint border all round, so the glass's whole shape is distinct
// (D-1798414279).
const RIM_BASE: f32 = 0.26;

// How much light an edge facing it by `f` (-1 to 1) catches: most facing
// it, less facing away (through the glass).
fn catches(f: f32) -> f32 {
    return pow(max(f, 0.0), 2.2) + 0.7 * pow(max(-f, 0.0), 2.2);
}

// The light the four corners catch, at `p`: each by the way it faces, as
// far along the edges as 10 logical px past its arc. On a glass near square
// (an icon button) that would light its short edges from end to end: there it
// tapers all along them instead, by the angle from the corner seen from the
// middle, and turns into the other by twice as wide as tall. `inner` is the
// arcs' centres. Summed, so it's smooth where the nearest corner changes.
fn corners(p: vec2<f32>, inner: vec2<f32>, radius: f32, light: vec2<f32>, s: f32) -> f32 {
    let size = inner + radius;
    let wide = smoothstep(1.0, 2.0, max(size.x, size.y) / max(min(size.x, size.y), 1.0));
    let from_middle = p / max(length(p), 1e-4);
    var sum = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let way = vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
        let past = max(length(p - way * inner) - radius, 0.0) / (10.0 * s);
        let taper = pow(max(dot(from_middle, normalize(way * size)), 0.0), 5.0);
        sum += catches(dot(way, light) * 0.70711) * mix(taper, exp(-past * past), wide);
    }
    return sum;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.position.xy;
    if (p.x < in.clip.x || p.y < in.clip.y || p.x >= in.clip.z || p.y >= in.clip.w) {
        discard;
    }
    let s = globals.scale;
    let radius = min(in.params.x, min(in.half_size.x, in.half_size.y));
    // The rounded box's distance, and its outward normal.
    let q = abs(in.local) - in.half_size + vec2<f32>(radius);
    let o = max(q, vec2<f32>(0.0));
    let d = length(o) + min(max(q.x, q.y), 0.0) - radius;
    let coverage = clamp(0.5 - d, 0.0, 1.0);
    if (coverage <= 0.0) {
        discard;
    }
    let side = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), q.x > q.y);
    let len = length(o);
    let n = select(side, o / max(len, 1e-4), len > 1e-4) * sign(in.local);
    let strength = in.params.z;

    // The body: what's under it, frosted, its colours a little richer, and
    // the tint that keeps a title on it readable.
    var under = blurred(p, in.area, in.params.w, 0.5);
    under = vec4<f32>(
        clamp(mix(vec3<f32>(luminance(under.rgb)), under.rgb, 1.3), vec3<f32>(0.0), vec3<f32>(under.a)),
        under.a,
    );
    var body = over(under, in.tint, 1.0);

    // The light around it: the colour a little way out past the nearest
    // edge, very blurred. Straight alpha.
    // The nearest edge is a rounder box's than the glass's own when its
    // corners are tight: past the glow's depth in from an edge, which one
    // is nearest changes abruptly, and it would show as a crease.
    let depth = max(min(9.0 * s, min(in.half_size.x, in.half_size.y)), 1.0);
    let soft = max(radius, depth);
    let sq = abs(in.local) - in.half_size + vec2<f32>(soft);
    let so = max(sq, vec2<f32>(0.0));
    let sd = length(so) + min(max(sq.x, sq.y), 0.0) - soft;
    let toward = so / max(length(so), 1e-4) * sign(in.local);
    let around = blurred(p + toward * (in.params.y * 0.5 - min(sd, 0.0)), in.area, in.params.w, 1.6);
    let ambient = around.rgb / max(around.a, 1e-3);
    let light = luminance(ambient) * around.a;
    let brightest = max(ambient.r, max(ambient.g, ambient.b));
    let chroma = (brightest - min(ambient.r, min(ambient.g, ambient.b))) * around.a;

    // It glows into the edge, where it's colourful or brighter than the
    // body, and is gone before the middle (where the nearest edge changes).
    let near = clamp(1.0 + sd / depth, 0.0, 1.0);
    let excess = max(light - luminance(body.rgb), 0.0);
    let glow = near * near * clamp(chroma + excess, 0.0, 1.0) * 0.45 * strength;
    body = over(body, vec4<f32>(ambient, 1.0), glow);

    // The rim: a hairline outline, and just inside it the highlight,
    // brightest and widest facing the light, again (less) opposite it,
    // and taking the colour of what's around.
    // Lit up (hovered, pressed), all of it brightens, its dark parts most.
    let facing = dot(n, in.light.xy);
    let up = in.light.z;
    // Straight edges face one way all along, and would be lit as evenly as
    // a border: with tight corners, the light gathers at the corners and
    // fades along the edges from them. A capsule's ends turn enough.
    let tight = smoothstep(0.1, 0.3, 1.0 - radius / max(min(in.half_size.x, in.half_size.y), 1.0));
    let along = catches(facing);
    let caught = mix(along, min(0.2 * along + corners(in.local, in.half_size - radius, radius, in.light.xy, s), 1.0), tight);
    let lit = mix(caught, 1.0, 0.4 * up);
    let hair = max(0.5 * s, 1.0);
    let width = max(mix(0.6, 1.25, lit) * s, 1.0);
    let in_outline = clamp(d + hair + 0.5, 0.0, 1.0);
    let in_rim = clamp(d + hair + width + 0.5, 0.0, 1.0) * (1.0 - in_outline);
    let hue = ambient / max(brightest, 1e-3);
    let coloured = 0.6 * smoothstep(0.04, 0.3, brightest * around.a);
    let rim = vec4<f32>(mix(in.highlight.rgb, hue, coloured), in.highlight.a);
    let shine = clamp(mix(RIM_BASE, 1.0, lit) * (0.6 + 0.8 * light + 0.4 * up) + 0.35 * light, 0.0, 1.0);
    var c = over(body, rim, in_rim * shine * strength);
    // The outline darkens what's behind the glass, not its tint: that would
    // show through it as a line of the tint's colour.
    c = mix(c, over(under, in.outline, 1.0), in_outline);
    return c * coverage;
}
