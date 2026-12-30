// The strips (glass.rs's `apply`).

uniform sampler2D u_src;
uniform vec2 u_res;
uniform float u_cells;
uniform float u_angle;
uniform float u_eta;
uniform float u_distortion;
uniform float u_aberration;
uniform float u_fresnel;
uniform float u_r0;

#define TAPS 12

vec2 rotate(vec2 v, float a) {
  float s = sin(a), c = cos(a);
  return vec2(v.x * c - v.y * s, v.x * s + v.y * c);
}

void main() {
  vec2 uv = gl_FragCoord.xy / u_res;
  float aspect = u_res.x / u_res.y;

  // Parallel cylinders across the rotated, centred, square pattern space.
  vec2 p = rotate(vec2((uv.x - 0.5) * aspect, uv.y - 0.5), u_angle);
  float along = p.x * u_cells;
  float t = 2.0 * fract(along) - 1.0;
  float edge = cos(t * 1.5707963);
  float variation = 0.9 + 0.2 * fract(sin(floor(along) * 127.1) * 43758.545);
  vec2 n = rotate(vec2(sin(t * 1.5707963), 0.0), -u_angle);
  n.x /= aspect;
  n *= variation;

  // The view ray, straight in, bent by Snell's law (or mirrored, past the
  // critical angle); how far it moved is where the glass looks.
  vec2 incident = vec2(0.0, -1.0);
  float cosI = n.y;
  float sinT2 = u_eta * u_eta * (1.0 - cosI * cosI);
  vec2 bent;
  if (sinT2 > 1.0) {
    bent = incident + 2.0 * cosI * n;
  } else {
    bent = u_eta * incident + (u_eta * cosI - sqrt(1.0 - sinT2)) * n;
  }
  vec2 offset = (bent - incident) * u_distortion * 0.5 * (1.0 + 0.3 * (1.0 - edge)) / u_res;

  // Dispersion: taps along the offset, red weighted short, blue long.
  vec3 rgb = vec3(0.0);
  vec3 total = vec3(0.0);
  for (int i = 0; i < TAPS; i++) {
    float s = float(i) / float(TAPS - 1);
    vec3 w = exp(-4.0 * vec3(s * s, (s - 0.5) * (s - 0.5), (s - 1.0) * (s - 1.0)));
    rgb += texture2D(u_src, uv + offset * (1.0 + (s - 0.5) * u_aberration)).rgb * w;
    total += w;
  }
  rgb /= total;

  // Schlick Fresnel: the strips' edges catch the light.
  float f = u_r0 + (1.0 - u_r0) * pow(1.0 - max(edge, 0.1), 5.0);
  rgb = mix(rgb, rgb * 1.3 + 0.1, f * u_fresnel * 0.5);
  gl_FragColor = vec4(rgb, 1.0);
}
