// WebGL (GLSL ES 1.0): a picture blurred across, its radius a uniform, the
// loop stopping early (`break`), and a switch (`#ifdef GRAIN`).

precision highp float;
uniform sampler2D u_img;
uniform vec2 u_res;
uniform float u_radius;
uniform float u_dpr;
varying vec2 v_uv;

#define TAPS 16

float rand(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.545); }

void main() {
  float r = u_radius * 8.0 * u_dpr;
  vec4 sum = texture2D(u_img, v_uv);
  float total = 1.0;
  for (int i = 1; i <= TAPS; i++) {
    float d = float(i);
    if (d > r) break;
    vec2 o = vec2(d / u_res.x, 0.0);
    sum += texture2D(u_img, v_uv + o) + texture2D(u_img, v_uv - o);
    total += 2.0;
  }
  vec3 c = sum.rgb / total;
#ifdef GRAIN
  c += (rand(gl_FragCoord.xy) - 0.5) * 0.08;
#endif
  gl_FragColor = vec4(c, 1.0);
}
