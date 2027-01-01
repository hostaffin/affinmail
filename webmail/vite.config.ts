import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

export default defineConfig({
  plugins: [react()],
  build: {
    rollupOptions: {
      output: {
        // Stable vendor chunks: React is on every surface; the TipTap/
        // ProseMirror editor only arrives with the lazy composer chunk.
        manualChunks(id: string) {
          if (!id.includes('node_modules')) return undefined;
          if (/node_modules\/(react|react-dom|scheduler)\//.test(id)) return 'vendor-react';
          if (id.includes('@tiptap') || id.includes('prosemirror')) return 'vendor-editor';
          return undefined;
        },
      },
      input: {
        index: here('./index.html'),
        // Standalone :2083 owner domain panel (plain HTML, no framework).
        'domain-panel': here('./domain-panel/index.html'),
      },
    },
  },
  server: {
    port: 3000,
    // Same paths Caddy proxies in production, so `npm run dev` talks to the real server.
    proxy: {
      '/jmap': 'http://127.0.0.1:8080',
      '/api/v1': 'http://127.0.0.1:8090',
    },
  },
  // `vite preview` (used by Playwright) needs the same proxy so login hits local Stalwart.
  preview: {
    proxy: {
      '/jmap': 'http://127.0.0.1:8080',
      '/api/v1': 'http://127.0.0.1:8090',
    },
  },
  test: {
    globals: true,
  },
});
