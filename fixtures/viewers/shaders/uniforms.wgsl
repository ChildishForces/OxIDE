// One of each kind of uniform the preview's panel edits: a float, an
// integer, an unsigned one, two- three- and four-component vectors (a
// colour by its name), and the mouse, which the preview fills in.

struct Knobs {
    mouse: vec2f,
    resolution: vec2f,
    brightness: f32,
    bands: i32,
    seed: u32,
    offset: vec2f,
    color: vec3f,
    weights: vec4f,
}

@group(0) @binding(0) var<uniform> knobs: Knobs;

@fragment
fn fs_main(@builtin(position) frag: vec4f, @location(0) uv: vec2f) -> @location(0) vec4f {
    let bands = f32(max(knobs.bands, 1)) * 4.0;
    let p = uv + knobs.offset * 0.1;
    let stripe = step(0.5, fract(p.x * bands + f32(knobs.seed % 7u) * 0.1));
    let near = 1.0 - smoothstep(0.0, 60.0, distance(frag.xy, knobs.mouse));
    let mixed = dot(vec4f(p, stripe, near), knobs.weights) * 0.25;
    return vec4f(knobs.color * mixed * knobs.brightness, 1.0);
}
