// Glyph sprites sampled from the single-channel coverage atlas.
// Bounds and clip are already in physical px.

struct Globals {
    viewport: vec2<f32>,
    scale: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var atlas: texture_2d<f32>;

struct SpriteIn {
    @location(0) bounds: vec4<f32>,
    @location(1) clip: vec4<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) clip: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, s: SpriteIn) -> VsOut {
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let pos = s.bounds.xy + corner * s.bounds.zw;
    var out: VsOut;
    let ndc = pos / globals.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.texel = s.uv.xy + corner * s.uv.zw;
    out.color = s.color;
    out.clip = vec4<f32>(s.clip.xy, s.clip.xy + s.clip.zw);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.position.xy;
    if (p.x < in.clip.x || p.y < in.clip.y || p.x >= in.clip.z || p.y >= in.clip.w) {
        discard;
    }
    // Sprites are pixel-aligned 1:1 with atlas texels, so load, don't sample.
    let coverage = textureLoad(atlas, vec2<i32>(floor(in.texel)), 0).r;
    let a = in.color.a * coverage;
    return vec4<f32>(in.color.rgb * a, a);
}
