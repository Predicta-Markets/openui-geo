// @vitest-environment jsdom
// GeoMap with a RasterLayer written before a boundary VectorLayer, on a fake MapLibre map. The
// stacking proof: the raster's MapLibre layer ends up under the vector layer's first layer. It
// checks the final order and the last `before` the raster was added or moved with, not only the
// first addLayer call, because the order the layers load in can differ.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    /** Layer ids, bottom to top. */
    layers: string[] = [];
    sources = new Map<string, unknown>();
    /** The `before` argument of the last addLayer or moveLayer for each layer id. */
    befores = new Map<string, string | undefined>();
    styleLoad?: () => void;
    constructor() {
      maps.push(this);
    }
    addControl() {}
    remove() {}
    jumpTo() {}
    once(ev: string, fn: () => void) {
      if (ev === "style.load") this.styleLoad = fn;
    }
    loadStyle() {
      this.styleLoad?.();
    }
    getStyle() {
      return { layers: [] as { id: string; type: string }[] };
    }
    getZoom() {
      return 2;
    }
    setStyle() {
      this.layers = [];
      this.sources.clear();
    }
    on() {}
    off() {}
    setFilter() {}
    getLayer(id: string) {
      return this.layers.includes(id) ? { id } : undefined;
    }
    getSource(id: string) {
      return this.sources.get(id);
    }
    addSource(id: string, spec: unknown) {
      this.sources.set(id, spec);
    }
    removeSource(id: string) {
      this.sources.delete(id);
    }
    addLayer(spec: { id: string }, before?: string) {
      this.befores.set(spec.id, before);
      const at = before ? this.layers.indexOf(before) : -1;
      if (at < 0) this.layers.push(spec.id);
      else this.layers.splice(at, 0, spec.id);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer(id: string, before?: string) {
      this.befores.set(id, before);
      this.layers = this.layers.filter((l) => l !== id);
      const at = before ? this.layers.indexOf(before) : -1;
      if (at < 0) this.layers.push(id);
      else this.layers.splice(at, 0, id);
    }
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
import { RasterLayer, type RasterLayerProps } from "./RasterLayer";
import { VectorLayer, type VectorLayerProps } from "./VectorLayer";

const wards = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8"));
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

const RASTER: RasterLayerProps = { id: "rain", dataset: "ds_rain", colormap: "blues", range: [0, 100] };
const VECTOR: VectorLayerProps = { id: "change", dataset: "ds_wards", colorBy: "change_pct", scale: "diverging", breaks: [-5, 0, 10] };

function fetchImpl(gate?: Promise<void>) {
  return async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith("/v1/datasets/ds_rain")) return json({ id: "ds_rain", name: "Rain", kind: "raster" });
    if (url.endsWith("/v1/datasets/ds_wards")) return json({ id: "ds_wards", name: "Wards", kind: "vector" });
    if (url.includes("/v1/tiles/ds_rain.json")) return json(rainfall);
    if (url.includes("/v1/tiles/ds_wards.json")) {
      if (gate) await gate;
      return json(wards);
    }
    return new Response("{}", { status: 404 });
  };
}

async function render(gate?: Promise<void>) {
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: fetchImpl(gate) as typeof globalThis.fetch },
        createElement(
          GeoMap,
          {},
          // The raster is written first, so it sits under the boundary layer.
          createElement(RasterLayer, { key: "rain", ...RASTER }),
          createElement(VectorLayer, { key: "change", ...VECTOR }),
        ),
      ),
    );
  });
  await act(async () => fake.maps[fake.maps.length - 1]!.loadStyle());
  await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
  return fake.maps[fake.maps.length - 1]!;
}

describe("GeoMap with RasterLayer under a VectorLayer", () => {
  it("draws the raster under the boundary layer's first layer, in the final order", async () => {
    const map = await render();
    expect(map.layers.indexOf("rain-raster")).toBeGreaterThanOrEqual(0);
    expect(map.layers.indexOf("rain-raster")).toBeLessThan(map.layers.indexOf("change-fill"));
    expect(map.befores.get("rain-raster")).toBe("change-fill");
  });

  it("keeps that order when the boundary layer loads after the raster", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const map = await render(gate);
    await act(async () => release());
    await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
    expect(map.layers.indexOf("rain-raster")).toBeLessThan(map.layers.indexOf("change-fill"));
    expect(map.befores.get("rain-raster")).toBe("change-fill");
  });
});
