import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Resolve the package to its source so the host app runs without a prior build.
export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      "@predicta-markets/openui-geo/core": fileURLToPath(
        new URL("../../packages/openui-geo/src/core/index.ts", import.meta.url),
      ),
      "@predicta-markets/openui-geo/openui": fileURLToPath(
        new URL("../../packages/openui-geo/src/openui/index.ts", import.meta.url),
      ),
    },
  },
});
