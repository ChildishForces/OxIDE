// Rounded, bordered rectangles and soft shadows, one instance per quad.
// Inputs are logical px; `globals.scale` converts to physical px.

struct Globals {
    viewport: vec2<f32>, // physical px
    scale: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> globals: Globals;

struct QuadIn {
    @location(0) bounds: vec4<f32>,
    @location(1) clip: vec4<f32>,
    @location(2) background: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>, // border_width, corner_radius, blur, _
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,      // px from quad centre
    @location(1) half_size: vec2<f32>,
    @location(2) background: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>,
    @location(5) clip: vec4<f32>,       // physical px x0,y0,x1,y1
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, q: QuadIn) -> VsOut {
    let s = globals.scale;
    let blur = q.params.z * s;
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    // Expand the geometry by the blur radius so shadow falloff isn't cut off.
    let origin = q.bounds.xy * s - vec2<f32>(blur);
    let size = q.bounds.zw * s + vec2<f32>(blur * 2.0);
    let pos = origin + corner * size;

    var out: VsOut;
    let ndc = pos / globals.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    let half = q.bounds.zw * s * 0.5;
    out.local = pos - (q.bounds.xy * s + half);
    out.half_size = half;
    out.background = q.background;
    out.border_color = q.border_color;
    out.params = vec4<f32>(q.params.x * s, q.params.y * s, blur, 0.0);
    out.clip = vec4<f32>(q.clip.xy * s, (q.clip.xy + q.clip.zw) * s);
    return out;
}

fn sd_rounded_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// A Gaussian-blurred rounded rectangle (Evan Wallace's closed form, as
// GPUI's): exact along x (`erf`), integrated along y with four samples.
// Corners fall off as a real blur does, lighter than the edges (D-200);
// a distance-based falloff kept them as dark as the edges.
const PI: f32 = 3.141592653589793;

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (sqrt(2.0 * PI) * sigma);
}

// erf, approximated (Abramowitz and Stegun 7.1.27), for two values.
fn erf2(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    r = r * r;
    return s - s / (r * r);
}

// The blurred box's coverage along x at height y (from its centre), its
// width narrowed by the rounded corner at that height.
fn blur_along_x(x: f32, y: f32, sigma: f32, corner: f32, half: vec2<f32>) -> f32 {
    let delta = min(half.y - corner - abs(y), 0.0);
    let curved = half.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf2((x + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

fn shadow(p: vec2<f32>, half: vec2<f32>, corner: f32, sigma: f32) -> f32 {
    let low = p.y - half.y;
    let high = p.y + half.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var alpha = 0.0;
    for (var i = 0; i < 4; i++) {
        alpha += blur_along_x(p.x, p.y - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y += step;
    }
    return alpha;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.position.xy;
    if (p.x < in.clip.x || p.y < in.clip.y || p.x >= in.clip.z || p.y >= in.clip.w) {
        discard;
    }
    let border = in.params.x;
    let radius = min(in.params.y, min(in.half_size.x, in.half_size.y));
    let blur = in.params.z;
    let d = sd_rounded_box(in.local, in.half_size, radius);

    var color: vec4<f32>;
    if (blur > 0.0) {
        // Shadow: a Gaussian blur of the rounded box, 3σ = `blur` (the
        // geometry's margin), so an edge is at half strength as before.
        let a = shadow(in.local, in.half_size, radius, blur / 3.0);
        color = vec4<f32>(in.background.rgb, in.background.a * a);
    } else {
        let coverage = clamp(0.5 - d, 0.0, 1.0);
        // Inside the border band (d > -border) blend towards the border
        // color, premultiplied: blending straight colours would pull a
        // border against a transparent fill (an island's corner ring)
        // toward black at its anti-aliased inner edge (D-132).
        let inner = clamp(0.5 - (d + border), 0.0, 1.0);
        let fill = vec4<f32>(in.background.rgb * in.background.a, in.background.a);
        var c = fill;
        if (border > 0.0) {
            let edge = vec4<f32>(in.border_color.rgb * in.border_color.a, in.border_color.a);
            c = mix(edge, fill, inner);
        }
        return c * coverage;
    }
    // Premultiplied output.
    return vec4<f32>(color.rgb * color.a, color.a);
}
