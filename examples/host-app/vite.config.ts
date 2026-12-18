/// <reference types="vitest/config" />
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig, loadEnv } from "vite";

// Resolve the package to its source so the host app runs without a prior build.
const src = (path: string) => fileURLToPath(new URL(`../../packages/openui-geo/src/${path}`, import.meta.url));

export default defineConfig(({ mode }) => {
  // The page calls geo-server on its own origin. In dev, Vite forwards /v1 to VITE_GEO_SERVER_URL.
  const env = loadEnv(mode, fileURLToPath(new URL(".", import.meta.url)), "VITE_");
  const geoServer = env.VITE_GEO_SERVER_URL || "http://localhost:8080";
  return {
    plugins: [react()],
    resolve: {
      alias: {
        "@predicta-markets/openui-geo/core": src("core/index.ts"),
        "@predicta-markets/openui-geo/openui": src("openui/index.ts"),
      },
    },
    server: {
      proxy: { "/v1": { target: geoServer, changeOrigin: true } },
    },
    test: {
      environment: "node",
      include: ["src/**/*.test.{ts,tsx}"],
    },
  };
});
