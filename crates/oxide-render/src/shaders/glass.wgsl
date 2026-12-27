// A piece of glass (`scene::Glass`, D-1798329864): what's under it frosted and tinted,
// its edge lit by the colours around it. No refraction: nothing under it is
// displaced.
//
// `src` is a blur pyramid (`backdrop.wgsl`'s `fs_down`) of the glass's
// bounds grown by its reach, so the colours just outside it can be read.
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
    @location(6) params: vec4<f32>,    // corner radius, reach (logical px), strength, blur lod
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
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, g: GlassIn) -> VsOut {
    let s = globals.scale;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let pos = (g.bounds.xy + corner * g.bounds.zw) * s;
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
    return out;
}

// The pyramid at `p` (physical px in the target), a 4-tap tent at the
// level's texel size so coarse levels don't show their blocks.
fn blurred(p: vec2<f32>, area: vec4<f32>, lod: f32) -> vec4<f32> {
    let uv = (p - area.xy) / area.zw;
    let h = 0.5 * exp2(floor(lod)) / area.zw;
    var c = textureSampleLevel(src, samp, uv + vec2<f32>(-h.x, -h.y), lod);
    c += textureSampleLevel(src, samp, uv + vec2<f32>(h.x, -h.y), lod);
    c += textureSampleLevel(src, samp, uv + vec2<f32>(-h.x, h.y), lod);
    c += textureSampleLevel(src, samp, uv + vec2<f32>(h.x, h.y), lod);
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

// Where the light comes from: above, a little to the left.
const LIGHT: vec2<f32> = vec2<f32>(-0.5547, -0.8321);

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
    var under = blurred(p, in.area, in.params.w);
    under = vec4<f32>(
        clamp(mix(vec3<f32>(luminance(under.rgb)), under.rgb, 1.3), vec3<f32>(0.0), vec3<f32>(under.a)),
        under.a,
    );
    var body = over(under, in.tint, 1.0);

    // The light around it: the colour a little way out past the nearest
    // edge, very blurred. Straight alpha.
    let around = blurred(p + n * (in.params.y * 0.5 - d), in.area, in.params.w + 0.5);
    let ambient = around.rgb / max(around.a, 1e-3);
    let light = luminance(ambient) * around.a;
    let brightest = max(ambient.r, max(ambient.g, ambient.b));
    let chroma = (brightest - min(ambient.r, min(ambient.g, ambient.b))) * around.a;

    // It glows into the edge, where it's colourful or brighter than the
    // body, and is gone before the middle (where the nearest edge changes).
    let depth = min(9.0 * s, radius);
    let near = clamp(1.0 + d / max(depth, 1.0), 0.0, 1.0);
    let excess = max(light - luminance(body.rgb), 0.0);
    let glow = near * near * clamp(chroma + excess, 0.0, 1.0) * 0.45 * strength;
    body = over(body, vec4<f32>(ambient, 1.0), glow);

    // The rim: a hairline outline, and just inside it the highlight,
    // brightest and widest facing the light, again (less) opposite it,
    // and taking the colour of what's around.
    let facing = dot(n, LIGHT);
    let lit = pow(max(facing, 0.0), 2.2) + 0.7 * pow(max(-facing, 0.0), 2.2);
    let hair = max(0.5 * s, 1.0);
    let width = max(mix(0.6, 1.25, lit) * s, 1.0);
    let in_outline = clamp(d + hair + 0.5, 0.0, 1.0);
    let in_rim = clamp(d + hair + width + 0.5, 0.0, 1.0) * (1.0 - in_outline);
    let hue = ambient / max(brightest, 1e-3);
    let coloured = 0.6 * smoothstep(0.04, 0.3, brightest * around.a);
    let rim = vec4<f32>(mix(in.highlight.rgb, hue, coloured), in.highlight.a);
    let shine = clamp((0.12 + 0.88 * lit) * (0.6 + 0.8 * light) + 0.35 * light, 0.0, 1.0);
    var c = over(body, rim, in_rim * shine * strength);
    c = over(c, in.outline, in_outline);
    return c * coverage;
}
