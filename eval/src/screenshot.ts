// Live mode only (`--screenshots`): draws one answer on the host app's /eval/ page in headless
// chromium and saves a PNG under eval/screenshots/ (git-ignored). It needs the host app running at
// EVAL_HOST_URL and a browser (`pnpm -C eval exec playwright install chromium`). The replay job never
// runs this: it needs only node, because headless WebGL may not exist on a CI runner.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { EVAL_DIR } from "./paths";

export const SCREENSHOT_DIR = join(EVAL_DIR, "screenshots");

export interface ScreenshotOptions {
  hostUrl: string;
  id: string;
  lang: string;
  outDir?: string;
}

export async function screenshotAnswer(opts: ScreenshotOptions): Promise<string> {
  // Loaded here, so the replay and the tests never import the browser library.
  const { chromium } = await import("playwright");
  const outDir = opts.outDir ?? SCREENSHOT_DIR;
  mkdirSync(outDir, { recursive: true });
  const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
  try {
    const page = await browser.newPage({ viewport: { width: 960, height: 720 } });
    const url = `${opts.hostUrl.replace(/\/+$/, "")}/eval/?lang=${encodeURIComponent(opts.lang)}`;
    await page.goto(url, { waitUntil: "networkidle" });
    await page.waitForSelector("#eval-render", { timeout: 30_000 });
    const file = join(outDir, `${opts.id}.png`);
    await page.screenshot({ path: file, fullPage: true });
    return file;
  } finally {
    await browser.close();
  }
}
