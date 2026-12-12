import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  base: './',
  build: {
    target: 'es2021',
    cssCodeSplit: false,
    assetsInlineLimit: 8192
  },
  server: {
    port: 1420,
    strictPort: true
  }
});
