import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

// `cargo build` builds the web app into the program, see build.rs. While working
// on the interface, `pnpm dev` shows changes at once. It takes everything
// else from a service running on this computer.
export default defineConfig({
  plugins: [svelte()],
  build: {
    // The first ones with `light-dark()`. For older ones, Vite replaces it with something that
    // only follows the device, and not the theme that the user has chosen (THM-1).
    cssTarget: ['chrome123', 'edge123', 'firefox120', 'safari17.5'],
    // The second page is only for the desktop app, see src/overlay.svelte.ts.
    rolldownOptions: { input: ['index.html', 'overlay.html'] },
  },
  server: {
    proxy: {
      '/live': { target: 'http://localhost:8080', ws: true },
      '/sign-': 'http://localhost:8080',
      '/recover': 'http://localhost:8080',
      '/delete-account': 'http://localhost:8080',
      '/appearance': 'http://localhost:8080',
      '/do-not-disturb': 'http://localhost:8080',
      '/block': 'http://localhost:8080',
      '/push-to-talk': 'http://localhost:8080',
      '/keys': 'http://localhost:8080',
      '/theme': 'http://localhost:8080',
      '/reduced-motion': 'http://localhost:8080',
      '/volumes': 'http://localhost:8080',
      '/chat': 'http://localhost:8080',
      '/report': 'http://localhost:8080',
      '/admin': 'http://localhost:8080',
    },
  },
})
