// Passes 2 to 5: full-screen, in GL's y-up texture space.

void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }
