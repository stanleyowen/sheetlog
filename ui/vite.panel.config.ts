import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// The Office panel and the website, built into the folder the relay serves.
export default defineConfig({
  plugins: [react()],
  publicDir: 'panel-public',
  build: { target: 'es2022', outDir: '../apps/relay/public', emptyOutDir: true, modulePreload: { polyfill: false }, rollupOptions: { input: ['panel.html', 'site/index.html'] } },
});
