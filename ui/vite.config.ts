import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm dev` talks to a `bowerbird` on its default address.
const SERVER = "http://127.0.0.1:7979";
export default defineConfig({
  plugins: [react()],
  server: {
    // Setting `allow` replaces Vite's default, so the project root is listed too.
    fs: { allow: ["../crates/bowerbird-media-reader/src/process", "."] },
    proxy: { "/api": SERVER, "/auth": SERVER, "/.well-known": SERVER },
  },
});
