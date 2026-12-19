// @vitest-environment jsdom
// ScenarioCompare as the root of a library (geoLibrary with root "ScenarioCompare"): the model's
// Lang reaches the component, and the two sides draw from the mocked dataset and TileJSON.
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: { layers: string[]; sources: Set<string> }[] = [];
  class FakeMap {
    layers: string[] = [];
    sources = new Set<string>();
    center = { lng: 0, lat: 20 };
    zoom = 2;
    // GeoMap turns rotation off on maps with a controlled view, as ScenarioCompare's are.
    touchZoomRotate = { disableRotation() {} };
    keyboard = { disableRotation() {} };
    constructor() {
      maps.push(this);
    }
    addControl() {}
    remove() {}
    once() {}
    on() {}
    off() {}
    getCenter() {
      return this.center;
    }
    getZoom() {
      return this.zoom;
    }
    getStyle() {
      return { layers: [] };
    }
    jumpTo() {}
    setStyle() {}
    getLayer(id: string) {
      return this.layers.includes(id) ? { id } : undefined;
    }
    getSource(id: string) {
      return this.sources.has(id) ? {} : undefined;
    }
    addSource(id: string) {
      this.sources.add(id);
    }
    removeSource(id: string) {
      this.sources.delete(id);
    }
    addLayer(spec: { id: string }) {
      this.layers.push(spec.id);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer() {}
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

import { Renderer } from "@openuidev/react-lang";
import { GeoProvider } from "../../src/core/provider";
import { geoLibrary } from "../../src/openui/index";

const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });
const fetchImpl = async (input: RequestInfo | URL) => {
  const url = String(input);
  if (url.includes("/v1/datasets/")) return json({ id: "proj_population", name: "Population", kind: "projection" });
  return json({
    tiles: ["https://geo.test/v1/tiles/proj_population/{z}/{x}/{y}.pbf"],
    vector_layers: [{ id: "areas", fields: { pcode: "string", change_pct: "number", scenario: "string" } }],
  });
};

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let host: HTMLDivElement | undefined;
afterEach(() => {
  host?.remove();
  host = undefined;
  fake.maps.length = 0;
});

async function show(response: string) {
  host = document.createElement("div");
  document.body.append(host);
  const library = geoLibrary({ root: "ScenarioCompare" });
  await act(async () => {
    createRoot(host!).render(createElement(GeoProvider, { endpoint: "https://geo.test", fetch: fetchImpl as typeof fetch }, createElement(Renderer, { response, library })));
  });
  for (let i = 0; i < 4; i++) await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
  return host!;
}

describe("ScenarioCompare through the Renderer", () => {
  it("is the root when the library names it, and draws both sides from one dataset", async () => {
    const h = await show(
      `root = ScenarioCompare({"dataset": "proj_population", "scenario": "low"}, {"dataset": "proj_population", "scenario": "high"}, "change_pct", "diverging", [-5, 0, 10], null, null, null, null, "swipe")`,
    );
    expect(h.querySelector('[role="alert"]')).toBeNull();
    expect(h.querySelector('[role="slider"][aria-label="Comparison divider"]')).not.toBeNull();
    expect(fake.maps.length).toBe(2);
    expect(fake.maps.every((m) => m.layers.some((l) => l.endsWith("-fill")))).toBe(true);
  });

  it("shows the schema's problem and draws nothing when the two sides are the same", async () => {
    const h = await show(
      `root = ScenarioCompare({"dataset": "proj_population", "scenario": "low"}, {"dataset": "proj_population", "scenario": "low"}, "change_pct", "diverging", [-5, 0, 10])`,
    );
    expect(h.querySelector('[role="alert"]')?.textContent).toContain("same view");
    expect(fake.maps.length).toBe(0);
  });
});
