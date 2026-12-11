import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm dev` talks to a `bowerbird serve` on its default address.
export default defineConfig({
  plugins: [react()],
  build: {
    // Inlined as a data: URL, the favicon would have no file to fetch or cache.
    assetsInlineLimit: (file) => (file.endsWith(".svg") ? false : undefined),
  },
  server: {
    // The brand SVGs live in ../assets so the README shares the one copy.
    // Setting `allow` replaces Vite's default, so the project root is listed too.
    fs: { allow: ["../assets/brand", "."] },
    proxy: { "/api": "http://127.0.0.1:7979" },
  },
});
