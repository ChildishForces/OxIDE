// The Book of Shaders' style (WebGL, GLSL ES): no `#version`, loose
// uniforms and `gl_FragColor`. OxIDE rewrites it into GLSL 450 for the
// preview, and fills in `u_resolution`, `u_mouse` and `u_time`.

#ifdef GL_ES
precision mediump float;
#endif

uniform vec2 u_resolution;
uniform vec2 u_mouse;
uniform float u_time;

void main() {
    vec2 st = gl_FragCoord.xy / u_resolution.xy;
    vec2 m = u_mouse / u_resolution;
    vec3 color = vec3(st.x, st.y, abs(sin(u_time)));
    float ring = abs(distance(st, m) - 0.2);
    color *= smoothstep(0.0, 0.02, ring);
    gl_FragColor = vec4(color, 1.0);
}
