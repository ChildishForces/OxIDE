import type { Plugin } from 'vite';

/** The file extensions loaded as GLSL source. */
const SHADER = /\.(glsl|vert|frag)$/;

/**
 * Loads shader files (`.glsl`, `.vert`, `.frag`) as their source text, so a
 * module can `import FRAGMENT from './blur.frag'` and hand the string to
 * WebGL or Three.js. Imports with a query (`?url`, `?raw`) are left to Vite.
 */
export function glsl(): Plugin {
  return {
    name: 'oxide-site:glsl',
    enforce: 'pre',
    transform(source, id) {
      if (!SHADER.test(id)) return null;
      return { code: `export default ${JSON.stringify(source)};`, map: null };
    },
  };
}
