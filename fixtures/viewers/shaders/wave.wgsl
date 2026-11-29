// Vertex and fragment in one file: the vertex stage moves the mesh's
// vertices along their normals in a travelling wave, the fragment stage
// lights it. The preview fills in `time` and `mvp`; `amplitude`,
// `frequency` and `light` are yours.

struct Params {
    mvp: mat4x4f,
    time: f32,
    amplitude: f32,
    frequency: f32,
    light: vec3f,
}

@group(0) @binding(0) var<uniform> params: Params;

struct VertexOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) normal: vec3f,
}

@vertex
fn vs_main(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
) -> VertexOut {
    let phase = uv.x * params.frequency * 12.566 + params.time * 2.0;
    let lift = sin(phase) * params.amplitude * 0.08;
    var out: VertexOut;
    out.position = params.mvp * vec4f(position + normal * lift, 1.0);
    out.uv = uv;
    out.normal = normal;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4f {
    let lit = max(dot(normalize(in.normal), normalize(params.light)), 0.0);
    let base = vec3f(in.uv, 0.9);
    return vec4f(base * (0.2 + 0.8 * lit), 1.0);
}
