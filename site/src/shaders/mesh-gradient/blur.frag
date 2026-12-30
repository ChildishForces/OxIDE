// Progressive blur (blur.rs): a separable Gaussian (sigma = r/3), across in one
// pass and down in the next, its radius growing from the top of the box to
// its bottom. The second pass (FINAL) also lets the picture into the page:
// dimmed by the strength prop, darker behind the text, faded out at the
// bottom.

uniform sampler2D u_src;
uniform vec2 u_res;
uniform vec2 u_inset;
uniform float u_design;
uniform vec2 u_dir;
uniform float u_top;
uniform float u_bottom;
uniform float u_fades;
uniform float u_from;
uniform vec3 u_base;
uniform float u_intensity;

#define TAPS 32

void main() {
  vec2 uv = gl_FragCoord.xy / u_res;
  // Where in the visible box (the canvas overhangs it), y up.
  vec2 box = (gl_FragCoord.xy - u_inset) / (u_res - 2.0 * u_inset);

  // Down the box from its top.
  float down = clamp(1.0 - box.y, 0.0, 1.0);
  float r = mix(u_top, u_bottom, smoothstep(u_from, 1.0, down));

  vec4 sum = texture2D(u_src, uv);
  if (r >= 0.5) {
    float sigma = r / 3.0;
    float step = max(1.0, r / float(TAPS));
    float n = ceil(r / step);
    float total = 1.0;
    for (int i = 1; i <= TAPS; i++) {
      float fi = float(i);
      if (fi > n) break;
      float d = fi * step;
      float w = exp(-d * d / (2.0 * sigma * sigma));
      vec2 o = u_dir * d / u_res;
      sum += (texture2D(u_src, uv + o) + texture2D(u_src, uv - o)) * w;
      total += 2.0 * w;
    }
    sum /= total;
  }
  vec3 col = sum.rgb;

#ifdef FINAL
  // Already the page's darks; the strength prop lets it down further still.
  col = mix(u_base, col, u_intensity);

  if (u_fades > 0.5) {
    // Darker behind the text (the hero's middle), so it reads on any colour.
    // Measured from the top, in the box it was designed for (u_design, CSS
    // pixels), so a taller box keeps it where the text is.
    float boxH = u_res.y - 2.0 * u_inset.y;
    vec2 q = vec2(box.x, 1.0 - (1.0 - box.y) * boxH / u_design);
    vec2 mid = vec2(0.5, 0.72);
    float behind = exp(-pow(distance(q * vec2(1.3, 1.0), mid * vec2(1.3, 1.0)) * 2.4, 2.0));
    col = mix(col, u_base, behind * 0.6);

    // Fades into the page at the bottom, so the section has no edge.
    // (Over the bottom 55% of the designed box's height.)
    col = mix(u_base, col, smoothstep(0.0, 0.55 * u_design / boxH, box.y));
  }
#endif
  gl_FragColor = vec4(col, 1.0);
}
