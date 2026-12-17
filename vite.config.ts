import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  // Keep Rust compiler errors visible in the `tauri dev` terminal
  clearScreen: false,
  server: {
    // Must match build.devUrl in src-tauri/tauri.conf.json
    port: 1420,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**', '**/reference/**'] },
  },
});
