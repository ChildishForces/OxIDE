// Frost: crosses of five taps at three radii, blended (glass.rs's `frosted`).

uniform sampler2D u_src;
uniform vec2 u_res;
uniform float u_radius;
vec4 cross5(vec2 uv, vec2 r) {
  return texture2D(u_src, uv) * 0.4
    + (texture2D(u_src, uv - vec2(r.x, 0.0)) + texture2D(u_src, uv + vec2(r.x, 0.0))
     + texture2D(u_src, uv - vec2(0.0, r.y)) + texture2D(u_src, uv + vec2(0.0, r.y))) * 0.15;
}
void main() {
  vec2 uv = gl_FragCoord.xy / u_res;
  vec2 r = u_radius / u_res;
  gl_FragColor = cross5(uv, r * 0.3) * 0.2 + cross5(uv, r * 0.6) * 0.3 + cross5(uv, r) * 0.5;
}
