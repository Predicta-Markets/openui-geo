// @vitest-environment jsdom
// Renders every canned answer through the OpenUI Renderer, in jsdom, with MapLibre and deck.gl
// replaced by stubs and every request answered in memory. No browser, network or model.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { Renderer, type OpenUIError } from "@openuidev/react-lang";
import { GeoProvider } from "@predicta-markets/openui-geo/core";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { geoLibrary } from "@predicta-markets/openui-geo/openui";
import { FIXTURES, fixtureById, fixtureLines } from "./fixtures";

vi.mock("maplibre-gl", () => ({
  Map: class {
    zoomIn = vi.fn();
    zoomOut = vi.fn();
    addControl = vi.fn();
    remove = vi.fn();
    jumpTo = vi.fn();
    setStyle = vi.fn();
    getLayer = vi.fn();
    getSource = vi.fn();
    on = vi.fn();
    off = vi.fn();
    once = vi.fn();
    getZoom = vi.fn(() => 2);
    getStyle = vi.fn(() => ({ layers: [] }));
    addSource = vi.fn();
    addLayer = vi.fn();
    removeLayer = vi.fn();
    removeSource = vi.fn();
    moveLayer = vi.fn();
    setFilter = vi.fn();
    setLayoutProperty = vi.fn();
    setPaintProperty = vi.fn();
    setLayerZoomRange = vi.fn();
  },
  Popup: class {},
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

const testdata = (file: string) => join(__dirname, "../../../testdata", file);

const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });

/** A two-row geography join, as GET /v1/geographies/match/{id} returns it. */
const matchView = {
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

/** Answers from testdata/: a point query gets the recorded Arrow stream, a tile request its TileJSON. */
const stubFetch = vi.fn(async (input: RequestInfo | URL) => {
  const url = String(input);
  if (url.endsWith("/v1/query")) {
    return new Response(readFileSync(testdata("stages_sample.arrow")), {
      status: 200,
      headers: { "content-type": "application/vnd.apache.arrow.stream" },
    });
  }
  if (url.includes("/v1/geographies/match/")) return json(matchView);
  if (/\/v1\/datasets\/ds_/.test(url)) {
    const id = url.split("/").pop() ?? "";
    return json({ id, name: "Sample", kind: id.includes("rainfall") ? "raster" : "vector" });
  }
  return json({
    tilejson: "3.0.0",
    tiles: ["https://tiles.example.test/{z}/{x}/{y}.pbf"],
    vector_layers: [{ id: "wards", fields: { pcode: "String", ward_name: "String", parent_pcode: "String" } }],
    bounds: [36.6, -1.4, 36.95, -1.2],
    minzoom: 8,
    maxzoom: 12,
  });
});

const datasets = { wards_sample: "ds_wards_sample", stages_sample: "ds_stages_sample", rainfall_sample: "ds_rainfall_sample", messy_wards_join: "ds_messy_wards_join" };

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let host: HTMLDivElement | undefined;
afterEach(() => {
  host?.remove();
  host = undefined;
});

describe("canned answers render", () => {
  it.each(FIXTURES.map((f) => [f.id]))("%s renders with no errors", async (id) => {
    const fixture = fixtureById(id);
    const errors: OpenUIError[] = [];
    host = document.createElement("div");
    document.body.append(host);
    const response = fixtureLines(id, datasets).join("\n");
    await act(async () => {
      createRoot(host!).render(
        createElement(
          GeoProvider,
          { endpoint: "", fetch: stubFetch as unknown as typeof fetch },
          createElement(Renderer, {
            response,
            library: geoLibrary({ root: fixture.root }),
            onError: (e: OpenUIError[]) => errors.push(...e),
          }),
        ),
      );
    });
    await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
    expect(errors.filter((e) => e.severity !== "warning")).toEqual([]);
    const alerts = [...host.querySelectorAll('[role="alert"]')].map((a) => a.textContent ?? "");
    expect(alerts).toEqual([]);
  });
});
