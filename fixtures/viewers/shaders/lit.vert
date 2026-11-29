#version 450
// A vertex shader with its fragment shader beside it (`lit.frag`): the
// preview pairs files of the same name. It twists the mesh about its
// vertical axis; the preview fills in `mvp`, `model` and `time`.

layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 uv;

layout(location = 0) out vec3 v_normal;
layout(location = 1) out vec2 v_uv;

layout(set = 0, binding = 0) uniform Transform {
    mat4 mvp;
    mat4 model;
    float time;
    float twist;
};

void main() {
    float a = position.y * twist * sin(time);
    float c = cos(a);
    float s = sin(a);
    vec3 p = vec3(position.x * c - position.z * s, position.y, position.x * s + position.z * c);
    vec3 n = vec3(normal.x * c - normal.z * s, normal.y, normal.x * s + normal.z * c);
    v_normal = mat3(model) * n;
    v_uv = uv;
    gl_Position = mvp * vec4(p, 1.0);
}
