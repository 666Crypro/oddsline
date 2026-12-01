import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  base: process.env.BASE_PATH ?? "/oddsline/",
  define: { "process.env": {}, global: "globalThis" },
  resolve: { dedupe: ["@solana/web3.js", "@anchor-lang/core", "bn.js", "buffer"] },
  build: { chunkSizeWarningLimit: 2000 },
});
