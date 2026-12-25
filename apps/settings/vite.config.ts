import { defineConfig } from 'vite'
import solid from 'vite-plugin-solid'

export default defineConfig({
  plugins: [solid()],
  clearScreen: false,
  publicDir: false,
  // Fonts come from the repository's shared assets folder.
  // In a browser, widgets come from a desk run for it (desk/live.rs, the_panel_in_a_browser).
  server: { port: 1520, strictPort: true, fs: { allow: ['../..'] }, proxy: { '/desk': 'http://127.0.0.1:1521' } },
  build: { target: 'es2022', outDir: 'dist', emptyOutDir: true },
})
