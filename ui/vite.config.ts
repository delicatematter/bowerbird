import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm dev` talks to a `bowerbird serve` on its default address.
export default defineConfig({
  plugins: [react()],
  server: {
    proxy: { "/api": "http://127.0.0.1:7979" },
  },
});
