// A group's composite (D-266): the group was rendered into a texture the
// size of the target, at the same positions, premultiplied over
// transparent. This draws it into what's under it at `opacity`, moved by
// `offset`: each pixel reads the texel `offset` behind it (no filtering:
// the offset is whole device pixels), scaled by the opacity, and blended
// premultiplied, so the group fades as one image. A group scaled about
// its anchor (a menu growing from its corner, D-1139) reads its texels
// filtered (bilinear, by hand: the texture has no sampler); unscaled, it
// reads them exactly.

struct Globals {
    viewport: vec2<f32>, // physical px
    scale: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> globals: Globals;

@group(1) @binding(0) var src: texture_2d<f32>;

struct GroupIn {
    @location(0) bounds: vec4<f32>, // logical px, already moved by the offset
    @location(1) clip: vec4<f32>,   // logical px
    @location(2) params: vec4<f32>, // opacity, offset x, offset y (physical px), scale
    @location(3) anchor: vec4<f32>, // anchor x, y (physical px), _, _
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) clip: vec4<f32>, // physical px x0,y0,x1,y1
    @location(1) params: vec4<f32>,
    @location(2) anchor: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, g: GroupIn) -> VsOut {
    let s = globals.scale;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    // Whole device pixels, outward: edge pixels keep their coverage.
    let p0 = floor(g.bounds.xy * s);
    let p1 = ceil((g.bounds.xy + g.bounds.zw) * s);
    let pos = p0 + corner * (p1 - p0);
    var out: VsOut;
    let ndc = pos / globals.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.clip = vec4<f32>(g.clip.xy * s, (g.clip.xy + g.clip.zw) * s);
    out.params = g.params;
    out.anchor = g.anchor;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.position.xy;
    if (p.x < in.clip.x || p.y < in.clip.y || p.x > in.clip.z || p.y > in.clip.w) {
        discard;
    }
    let size = vec2<i32>(textureDimensions(src, 0));
    let k = in.params.w;
    if (k == 1.0) {
        let at = vec2<i32>(floor(p - in.params.yz));
        if (at.x < 0 || at.y < 0 || at.x >= size.x || at.y >= size.y) {
            discard;
        }
        return textureLoad(src, at, 0) * in.params.x;
    }
    // The texel centre this pixel's centre came from, before the scale.
    let a = in.anchor.xy;
    let q = a + (p - in.params.yz - a) / k - vec2<f32>(0.5);
    let base = vec2<i32>(floor(q));
    let f = q - floor(q);
    let c00 = texel(base, size);
    let c10 = texel(base + vec2<i32>(1, 0), size);
    let c01 = texel(base + vec2<i32>(0, 1), size);
    let c11 = texel(base + vec2<i32>(1, 1), size);
    let c = mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
    return c * in.params.x;
}

// A texel, transparent outside the texture (premultiplied, so filtering
// towards it fades the edge).
fn texel(at: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    if (at.x < 0 || at.y < 0 || at.x >= size.x || at.y >= size.y) {
        return vec4<f32>(0.0);
    }
    return textureLoad(src, at, 0);
}
