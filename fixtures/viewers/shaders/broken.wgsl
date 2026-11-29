// An error on purpose: a vec3f returned where a vec4f is wanted. The
// preview shows the compiler's message, and the editor marks the line.

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    return vec3f(uv, 1.0);
}
