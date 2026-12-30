// The feature art's surface: the colour field, toned, with grain and a
// drafting grid over it (see src/lib/art-grid.ts).

precision highp float;
uniform sampler2D u_img;
// The whole picture as the panel covers it (object-fit: cover), in device
// pixels, and where the canvas sits in it (the crop, from its bottom left).
uniform vec2 u_cover;
uniform vec2 u_offset;
// CSS px in device px.
uniform float u_dpr;
uniform float u_tone;

// The page's background (--color-ox-bg): nothing in the art is darker. Done
// here rather than with a blend mode, which costs every frame it moves.
const vec3 PAGE = vec3(18.0, 19.0, 20.0) / 255.0;

float rand(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.545); }

// The picture at p (device pixels in the covered picture, y up), toned.
vec3 field(vec2 p) {
  vec3 c = texture2D(u_img, vec2(p.x / u_cover.x, 1.0 - p.y / u_cover.y)).rgb;
  return mix(c, clamp(3.14159 * pow(c, vec3(2.25)), 0.0, 1.0), u_tone);
}

// Fine monochrome grain, about +-1 (two hashes: softer than one).
float grain(vec2 p) { return rand(p) + rand(p + 17.31) - 1.0; }

void main() {
  vec2 p = gl_FragCoord.xy + u_offset;
  vec3 c = field(p) + grain(p) * 0.04;
  float gap = 24.0 * u_dpr;
  vec2 g = abs(fract(p / gap + 0.5) - 0.5) * gap;
  float line = 1.0 - smoothstep(0.0, max(1.0, u_dpr * 0.6), min(g.x, g.y));
  vec2 big = abs(fract(p / (gap * 4.0) + 0.5) - 0.5) * gap * 4.0;
  float mark = (1.0 - smoothstep(0.0, u_dpr, min(big.x, big.y)))
    * step(max(big.x, big.y), 5.0 * u_dpr);
  c += (line * 0.07 + mark * 0.35) * (0.4 + c);
  gl_FragColor = vec4(clamp(c, PAGE, vec3(1.0)), 1.0);
}
