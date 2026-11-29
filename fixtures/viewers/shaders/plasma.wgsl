// A plasma: a fragment shader on its own, drawn on the preview's plane or
// sphere. The preview fills in `time` and `resolution`; `speed`, `scale`
// and `tint` are in its Uniforms panel (each starts at 1).

struct Params {
    time: f32,
    speed: f32,
    scale: f32,
    resolution: vec2f,
    tint: vec3f,
}

@group(0) @binding(0) var<uniform> params: Params;

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let t = params.time * params.speed;
    let p = (uv - 0.5) * 4.0 * params.scale;
    let v = sin(p.x * 3.0 + t)
        + sin(p.y * 4.0 - t * 1.3)
        + sin((p.x + p.y) * 2.0 + t * 0.7)
        + sin(length(p) * 5.0 - t * 2.0);
    let c = 0.5 + 0.5 * cos(vec3f(0.0, 2.1, 4.2) + v * 1.5);
    return vec4f(c * params.tint, 1.0);
}
