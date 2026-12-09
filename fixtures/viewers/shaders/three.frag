// Three.js's ShaderMaterial: stripes along `vUv`, lit from the camera's side.

uniform float uTime;
uniform vec3 uColor;
uniform float uStripes;
varying vec2 vUv;
varying vec3 vNormal;
void main() {
  float s = step(0.5, fract(vUv.y * uStripes * 4.0 + uTime * 0.5));
  float light = 0.35 + 0.65 * max(dot(normalize(vNormal), vec3(0.0, 0.0, 1.0)), 0.0);
  gl_FragColor = vec4(mix(uColor * 0.3, uColor, s) * light, 1.0);
}
