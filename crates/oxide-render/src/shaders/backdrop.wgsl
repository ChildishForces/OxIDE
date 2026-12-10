// Progressive backdrop blur (D-138), in two parts.
//
// `fs_down`: one level of a blur pyramid, from the level above it: a dual
// filter (Kawase-style) downsample, the centre weighted 4 and four
// diagonal bilinear taps, so each level is a wider, smoother blur.
//
// `vs_main`/`fs_main`: the composite over the strip. The pyramid is
// sampled at a level that rises from 0 at the strip's bottom edge to
// `max_lod` at its top, with a 4-tap tent at that level's texel size so
// coarse levels don't show their blocks, then tinted toward `tint` by an
// amount that also rises toward the top.

struct Globals {
    viewport: vec2<f32>, // physical px
    scale: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> globals: Globals;

@group(1) @binding(0) var src: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

// ── Downsample ──────────────────────────────────────────────────────────

struct FullOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> FullOut {
    // One triangle covering the target.
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: FullOut;
    out.position = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

@fragment
fn fs_down(in: FullOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(src, 0));
    var c = textureSampleLevel(src, samp, in.uv, 0.0) * 4.0;
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(-texel.x, -texel.y), 0.0);
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(texel.x, -texel.y), 0.0);
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(-texel.x, texel.y), 0.0);
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(texel.x, texel.y), 0.0);
    return c / 8.0;
}

// ── Composite ───────────────────────────────────────────────────────────

struct BackdropIn {
    @location(0) bounds: vec4<f32>, // logical px
    @location(1) clip: vec4<f32>,   // logical px
    @location(2) tint: vec4<f32>,   // straight alpha: the tint at the top
    @location(3) params: vec4<f32>, // max_lod, from_bottom (0 or 1), strength, _
    @location(4) overlay: vec4<f32>, // straight alpha: the overlay at the top
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) params: vec4<f32>,
    @location(3) clip: vec4<f32>, // physical px x0,y0,x1,y1
    @location(4) overlay: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, b: BackdropIn) -> VsOut {
    let s = globals.scale;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let pos = b.bounds.xy * s + corner * b.bounds.zw * s;
    var out: VsOut;
    let ndc = pos / globals.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = corner;
    out.tint = b.tint;
    out.params = b.params;
    out.overlay = b.overlay;
    out.clip = vec4<f32>(b.clip.xy * s, (b.clip.xy + b.clip.zw) * s);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.position.xy;
    if (p.x < in.clip.x || p.y < in.clip.y || p.x >= in.clip.z || p.y >= in.clip.w) {
        discard;
    }
    // 1 at the top edge, 0 at the bottom. The mask fades out from the top
    // with a quad-out curve (maintainer, D-138): 1 - easeOutQuad(1 - t) = t²,
    // so the blur builds gently from the bottom edge and is strongest at
    // the top.
    // Upside down (D-223): strongest at the bottom edge instead.
    let t = select(1.0 - in.uv.y, in.uv.y, in.params.y > 0.5);
    // Scaled by its strength (D-224), to fade in and out.
    let ease = t * t * in.params.z;
    let lod = in.params.x * ease;
    let level = floor(lod);
    let texel = exp2(level) / vec2<f32>(textureDimensions(src, 0));
    // No spread at the bottom edge, so it meets the content below exactly.
    let h = texel * 0.5 * clamp(lod, 0.0, 1.0);
    var c = textureSampleLevel(src, samp, in.uv + vec2<f32>(-h.x, -h.y), lod);
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(h.x, -h.y), lod);
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(-h.x, h.y), lod);
    c += textureSampleLevel(src, samp, in.uv + vec2<f32>(h.x, h.y), lod);
    c = c / 4.0;
    // At the bottom edge (lod 0) it's the original pixels: no seam.
    let a = in.tint.a * ease;
    var rgb = mix(c.rgb, in.tint.rgb, a);
    // Then a plain gradient: the overlay colour at its alpha at the top,
    // transparent at the bottom (linear).
    rgb = mix(rgb, in.overlay.rgb, in.overlay.a * t * in.params.z);
    return vec4<f32>(rgb, 1.0);
}
