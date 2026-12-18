import { defineConfig } from "@playwright/test";

// Screens of the canned answers. The page runs under Vite; every request goes through page.route,
// so no geo-server, model or network is needed. Software GL lets headless chromium draw the maps.
export default defineConfig({
  testDir: "e2e",
  outputDir: "test-results",
  timeout: 10 * 60_000,
  workers: 1,
  reporter: [["list"]],
  use: {
    baseURL: "http://localhost:5173",
    viewport: { width: 800, height: 1000 },
    launchOptions: {
      args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
    },
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: "pnpm exec vite --port 5173 --strictPort",
    url: "http://localhost:5173",
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
  },
});
