import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects the dev server on a fixed port (tauri.conf.json's devUrl). 1430 keeps
// it apart from Dynamic Anki's 1420, so both apps can run in development at once.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // The code highlighter's language definitions make one large chunk. The app loads it
  // from disk, so its size doesn't matter.
  build: { chunkSizeWarningLimit: 2000 },
  server: {
    port: 1430,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/core/**", "**/sidecar/**", "**/target/**"] },
  },
});
