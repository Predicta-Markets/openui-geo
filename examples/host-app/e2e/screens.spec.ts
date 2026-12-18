// One screenshot per canned answer, and test-results/screens/compare.html placing each next to its
// mockup. Every request is answered from testdata/ or stubbed here; a request nothing answers fails
// the test. The look is for human eyes: this checks that each answer renders, not pixels.
import { test, expect, type Page, type Route } from "@playwright/test";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

const TESTDATA = fileURLToPath(new URL("../../../testdata/", import.meta.url));
const MOCKUPS = fileURLToPath(new URL("../../../docs/design/mockups/", import.meta.url));
const OUT = fileURLToPath(new URL("../test-results/screens/", import.meta.url));
const ORIGIN = "http://localhost:5173";

// A 1x1 transparent PNG, for raster tiles.
const PIXEL = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=", "base64");

const json = (route: Route, body: unknown) =>
  route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(body) });

/** A two-row geography join, as GET /v1/geographies/match/{id} returns it. */
const MATCH_VIEW = {
  join: "ds_messy_wards_join",
  source: "ds_messy_wards",
  column: "ward_name",
  target: "bnd_nairobi_wards",
  level: "ward",
  vintage: "2024",
  unmatched_rows: 1,
  total_rows: 2,
  accept_all_threshold: 0.9,
  rows: [
    { value: "Kangemi", row_count: 1, status: "auto", code: "KE047001", name: "Kangemi", confidence: 0.98, candidates: [] },
    { value: "Kangmi", row_count: 1, status: "unmatched", code: null, name: null, confidence: null, candidates: [] },
  ],
};

/** The wards TileJSON from testdata, with the columns the sample wards have. */
function wardsTileJson() {
  const base = JSON.parse(readFileSync(join(TESTDATA, "tilejson/wards_change.json"), "utf8"));
  return {
    ...base,
    vector_layers: [{ id: "wards", fields: { pcode: "String", ward_name: "String", parent_pcode: "String" } }],
  };
}

/** Answers the page's requests. Returns the URL of anything it did not answer (those are aborted). */
function answer(unrouted: string[]) {
  return async (route: Route) => {
    const url = new URL(route.request().url());
    const path = url.pathname;
    if (url.origin === ORIGIN && !path.startsWith("/v1/")) return route.continue();

    if (url.origin === ORIGIN) {
      if (path === "/v1/query") {
        return route.fulfill({
          status: 200,
          contentType: "application/vnd.apache.arrow.stream",
          body: readFileSync(join(TESTDATA, "stages_sample.arrow")),
        });
      }
      const dataset = /^\/v1\/datasets\/(ds_[A-Za-z0-9_-]+)$/.exec(path);
      if (dataset) return json(route, { id: dataset[1], name: "Sample", kind: dataset[1]!.includes("rainfall") ? "raster" : "vector" });
      const tiles = /^\/v1\/tiles\/(ds_[A-Za-z0-9_-]+)\.json$/.exec(path);
      if (tiles) return json(route, tiles[1]!.includes("rainfall") ? JSON.parse(readFileSync(join(TESTDATA, "tilejson/rainfall.json"), "utf8")) : wardsTileJson());
      if (path.startsWith("/v1/geographies/match/")) return json(route, MATCH_VIEW);
    }

    // Tiles named in the TileJSON. Vector tiles are empty; the raster gets a transparent pixel.
    if (url.host === "tiles.example.test") {
      if (path.includes("ds_rainfall")) return route.fulfill({ status: 200, contentType: "image/png", body: PIXEL });
      return route.fulfill({ status: 204, body: "" });
    }
    // Keyless basemap styles: an empty background style.
    if ((url.host === "tiles.openfreemap.org" || url.host === "basemaps.cartocdn.com") && path.endsWith(".json")) {
      return json(route, { version: 8, sources: {}, layers: [{ id: "bg", type: "background", paint: { "background-color": "#f4f4f2" } }] });
    }

    unrouted.push(route.request().url());
    return route.abort();
  };
}

function compareHtml(rows: { id: string; title: string; mockup: string }[]): string {
  const cells = rows
    .map((r) => {
      const mock = r.mockup ? `<img src="mockups/${r.mockup}" alt="Mockup: ${r.title}">` : "<p>no mockup</p>";
      return `<section><h2>${r.title}</h2><div class="pair"><figure><img src="${r.id}.png" alt="${r.title}"><figcaption>Rendered</figcaption></figure><figure>${mock}<figcaption>Mockup</figcaption></figure></div></section>`;
    })
    .join("\n");
  return `<!doctype html><meta charset="utf-8"><title>Canned answers next to mockups</title>
<style>body{font-family:system-ui,sans-serif;margin:24px;color:#111827}.pair{display:flex;gap:16px;align-items:flex-start}figure{margin:0;flex:1}img{max-width:100%;border:1px solid #e5e7eb}figcaption{color:#6b7280;font-size:12px}section{margin-bottom:32px}</style>
<h1>Canned answers</h1>
${cells}`;
}

test("every canned answer renders and gets a screen", async ({ page }) => {
  const unrouted: string[] = [];
  await page.route("**/*", answer(unrouted));
  mkdirSync(OUT, { recursive: true });

  await page.goto("/");
  const options = await page.getByLabel("Fixture").locator("option").evaluateAll((els) =>
    els.map((el) => ({ id: (el as HTMLOptionElement).value, title: el.textContent ?? "" })),
  );
  expect(options.length).toBeGreaterThan(0);

  const rows: { id: string; title: string; mockup: string }[] = [];
  for (const option of options) {
    await page.getByLabel("Fixture").selectOption(option.id);
    const section = page.locator(`section.answer[data-fixture="${option.id}"]`);
    await section.and(page.locator('[data-done="true"]')).waitFor({ timeout: 120_000 });
    expect(await section.locator('[role="alert"]').count(), `alerts in ${option.id}`).toBe(0);
    if (option.id !== "geography-match-review") {
      // The map canvas is drawn before the screenshot; wait for two frames so the layers are on it.
      await expect(section.locator(".maplibregl-canvas")).toBeAttached();
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    }
    await section.screenshot({ path: join(OUT, `${option.id}.png`) });
    rows.push({ id: option.id, title: option.title, mockup: (await section.getAttribute("data-mockup")) ?? "" });
  }

  // Mockups go next to the page, so the compare page works when the folder is uploaded as an artifact.
  mkdirSync(join(OUT, "mockups"), { recursive: true });
  for (const row of rows) {
    if (row.mockup) copyFileSync(join(MOCKUPS, basename(row.mockup)), join(OUT, "mockups", basename(row.mockup)));
  }
  writeFileSync(join(OUT, "compare.html"), compareHtml(rows));

  expect(unrouted, "requests nothing answered").toEqual([]);
});
