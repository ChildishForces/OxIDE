// A surface (D-333): a texture of its own (a live preview's frame) drawn
// into `bounds`, scaled to fit with linear filtering, at `opacity`, with
// optionally rounded corners. The texture holds straight-alpha sRGB bytes,
// sampled as they are (OxIDE blends in sRGB space, D-009); the output is
// premultiplied, as the other shaders'.

struct Globals {
    viewport: vec2<f32>, // physical px
    scale: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> globals: Globals;

@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct SurfaceIn {
    @location(0) bounds: vec4<f32>, // logical px
    @location(1) clip: vec4<f32>,   // logical px
    @location(2) params: vec4<f32>, // opacity, corner radius (logical px), _, _
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) clip: vec4<f32>,   // physical px x0,y0,x1,y1
    @location(2) rect: vec4<f32>,   // physical px x0,y0,x1,y1
    @location(3) params: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, s: SurfaceIn) -> VsOut {
    let k = globals.scale;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    let p0 = s.bounds.xy * k;
    let p1 = (s.bounds.xy + s.bounds.zw) * k;
    let pos = p0 + corner * (p1 - p0);
    var out: VsOut;
    let ndc = pos / globals.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = corner;
    out.clip = vec4<f32>(s.clip.xy * k, (s.clip.xy + s.clip.zw) * k);
    out.rect = vec4<f32>(p0, p1);
    out.params = vec4<f32>(s.params.x, s.params.y * k, 0.0, 0.0);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.position.xy;
    if (p.x < in.clip.x || p.y < in.clip.y || p.x > in.clip.z || p.y > in.clip.w) {
        discard;
    }
    let c = textureSample(tex, samp, in.uv);
    var cover = 1.0;
    let r = in.params.y;
    if (r > 0.0) {
        let half = (in.rect.zw - in.rect.xy) * 0.5;
        let centre = in.rect.xy + half;
        let q = abs(p - centre) - half + vec2<f32>(r, r);
        let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
        cover = clamp(0.5 - d, 0.0, 1.0);
    }
    let a = c.a * in.params.x * cover;
    return vec4<f32>(c.rgb * a, a);
}
