import { defineConfig } from "vite";

export default defineConfig({
  // Relative, so the built site works from any folder of a static host.
  base: "./",
  // The presets are read from the repository's own `presets/`.
  server: { fs: { allow: ["../.."] } },
  // Its wasm is found by URL, which pre-bundling would break.
  optimizeDeps: { exclude: ["brightfx-js"] },
});
