#version 450
// A drifting checkerboard: GLSL 450 (Vulkan-style), a fragment shader on
// its own. The preview fills in `time`; `cells` and `tint` are yours.

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 frag_color;

layout(set = 0, binding = 0) uniform Params {
    float time;
    float cells;
    vec3 tint;
};

void main() {
    vec2 p = uv * 8.0 * cells + vec2(time * 0.5, 0.0);
    float c = mod(floor(p.x) + floor(p.y), 2.0);
    vec3 dark = tint * 0.2;
    frag_color = vec4(mix(dark, tint, c), 1.0);
}
