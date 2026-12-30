import type { OssidoConfig } from '@ossido-labs/ossido/config'
import { fileURLToPath } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import { ossidoMdx } from '@ossido-labs/ossido-mdx/vite'
import { glsl } from './src/shaders/glsl.ts'

const config: OssidoConfig = {
  output: 'static',
  // OSSIDO_PORT: a build beside a running `npm run dev` (both want 3000).
  server: { port: Number(process.env.OSSIDO_PORT ?? 3000) },
  vite: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
    optimizeDeps: {
      exclude: ['@tailwindcss/oxide'],
    },
    plugins: [
      tailwindcss(),
      ossidoMdx(),
      // .glsl, .vert and .frag files import as their source text.
      glsl(),
    ],
  },
}

export default config
