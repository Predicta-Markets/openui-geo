// @vitest-environment jsdom
// A layer's data can arrive before the basemap style has loaded. MapLibre refuses addSource until
// then ("Style is not done loading"), so GeoMap waits for style.load and draws the layer after it.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    loaded = false;
    layers: string[] = [];
    sources = new Map<string, unknown>();
    listeners: Record<string, (() => void)[]> = {};
    constructor() {
      maps.push(this);
    }
    /** As MapLibre: the style loads later, and every style.load listener runs then. */
    finishStyle() {
      this.loaded = true;
      for (const fn of this.listeners["style.load"] ?? []) fn();
    }
    on(ev: string, fn: () => void) {
      (this.listeners[ev] ??= []).push(fn);
    }
    once(ev: string, fn: () => void) {
      this.on(ev, fn);
    }
    off() {}
    addControl() {}
    remove() {}
    jumpTo() {}
    /** `undefined` until the style has loaded, as MapLibre's is. */
    getStyle() {
      return this.loaded ? { layers: [] as { id: string; type: string }[] } : undefined;
    }
    getZoom() {
      return 2;
    }
    getLayer(id: string) {
      return this.layers.includes(id) ? { id } : undefined;
    }
    getSource(id: string) {
      return this.sources.get(id);
    }
    addSource(id: string, spec: unknown) {
      if (!this.loaded) throw new Error("Style is not done loading.");
      this.sources.set(id, spec);
    }
    removeSource(id: string) {
      this.sources.delete(id);
    }
    addLayer(spec: { id: string }) {
      if (!this.loaded) throw new Error("Style is not done loading.");
      this.layers.push(spec.id);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer() {}
    setStyle() {}
    setFilter() {}
    setLayoutProperty() {}
    setPaintProperty() {}
    setLayerZoomRange() {}
    zoomIn() {}
    zoomOut() {}
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import { RasterLayer } from "./RasterLayer";

const rainfall = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/rainfall.json"), "utf8"));

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  document.body.innerHTML = "";
});

const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });
const fetchImpl = async (input: RequestInfo | URL) => {
  const url = String(input);
  if (url.endsWith("/v1/datasets/ds_rain")) return json({ id: "ds_rain", name: "Rain", kind: "raster" });
  if (url.includes("/v1/tiles/ds_rain.json")) return json(rainfall);
  return new Response("{}", { status: 404 });
};

describe("GeoMap when a layer's data arrives before the style", () => {
  it("draws the layer once the style has loaded, without an error card", async () => {
    const host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () => {
      root!.render(
        createElement(
          GeoProvider,
          { endpoint: "http://geo.test", fetch: fetchImpl as typeof globalThis.fetch },
          createElement(GeoMap, {}, createElement(RasterLayer, { id: "rain", dataset: "ds_rain", colormap: "blues", range: [0, 100] })),
        ),
      );
    });
    // The TileJSON and dataset requests have resolved; the style has not loaded.
    await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
    const map = fake.maps[0]!;
    expect(map.layers).toEqual([]);
    await act(async () => map.finishStyle());
    expect(map.layers).toContain("rain-raster");
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });
});
