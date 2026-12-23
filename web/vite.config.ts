import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

// `cargo build` builds the web app into the program, see build.rs. While working
// on the interface, `pnpm dev` shows changes at once. It takes everything
// else from a service running on this computer.
export default defineConfig({
  plugins: [svelte()],
  build: {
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
      '/push-to-talk': 'http://localhost:8080',
      '/chat': 'http://localhost:8080',
    },
  },
})
