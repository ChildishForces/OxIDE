// Pass 1: the mesh, in the icon's own colours.

attribute vec3 a_color;
varying vec3 v_color;
void main() {
  v_color = a_color;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}
