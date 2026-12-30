// Shader files import as their source text (the glsl plugin in
// src/shaders/glsl.ts, registered in ossido.config.ts).

declare module '*.glsl' {
  const source: string;
  export default source;
}

declare module '*.vert' {
  const source: string;
  export default source;
}

declare module '*.frag' {
  const source: string;
  export default source;
}
