/// <reference types="vitest/config" />
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Resolve the package to its source so the host app runs without a prior build.
const src = (path: string) => fileURLToPath(new URL(`../../packages/openui-geo/src/${path}`, import.meta.url));

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      "@predicta-markets/openui-geo/core": src("core/index.ts"),
      "@predicta-markets/openui-geo/openui": src("openui/index.ts"),
    },
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
