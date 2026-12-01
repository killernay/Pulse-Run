import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// Tauri expects a fixed dev port.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // Settings imports the repo-root NOTICE.
    fs: { allow: ['..'] },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: {
    target: 'safari15',
    // Plotly is ~4.6 MB minified; it ships locally in the app bundle, so give it its own chunk.
    chunkSizeWarningLimit: 5000,
    rollupOptions: { output: { manualChunks: { plotly: ['plotly.js-dist-min'] } } },
  },
});
