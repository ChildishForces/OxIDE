#version 450
// The fragment shader for `lit.vert`: Lambert lighting, the colour from
// the mesh's texture coordinates. `light_dir` and `albedo` are yours.

layout(location = 0) in vec3 v_normal;
layout(location = 1) in vec2 v_uv;

layout(location = 0) out vec4 frag_color;

layout(set = 0, binding = 1) uniform Light {
    vec3 light_dir;
    vec3 albedo;
};

void main() {
    float lit = max(dot(normalize(v_normal), normalize(light_dir)), 0.0);
    vec3 base = albedo * vec3(v_uv, 1.0);
    frag_color = vec4(base * (0.15 + 0.85 * lit), 1.0);
}
