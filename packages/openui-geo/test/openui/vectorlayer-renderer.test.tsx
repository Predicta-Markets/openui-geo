// @vitest-environment jsdom
// VectorLayer and MapLegend through the OpenUI Renderer, with a recording fake map.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { Renderer } from "@openuidev/react-lang";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: { calls: string[] }[] = [];
  class FakeMap {
    calls: string[] = [];
    layers: string[] = [];
    constructor() {
      maps.push(this);
    }
    addControl() {}
    remove() {}
    jumpTo() {}
    setStyle() {}
    once() {}
    zoomIn() {}
    zoomOut() {}
    on() {}
    off() {}
    setFilter() {}
    getLayer(id: string) {
      return this.layers.includes(id) ? { id } : undefined;
    }
    getSource() {
      return undefined;
    }
    addSource() {
      this.calls.push("addSource");
    }
    removeSource() {}
    addLayer(spec: { id: string }) {
      this.calls.push(`addLayer ${spec.id}`);
      this.layers.push(spec.id);
    }
    removeLayer() {}
    moveLayer() {}
    getZoom() {
      return 2;
    }
    getStyle() {
      return { layers: [] };
    }
    setLayoutProperty() {}
    setPaintProperty() {}
    setLayerZoomRange() {}
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoProvider } from "../../src/core/provider";
import { geoLibrary } from "../../src/openui/index";

const tilejson = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8"));

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let host: HTMLDivElement | undefined;
afterEach(() => {
  host?.remove();
  fake.maps.length = 0;
});

const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });
const fetchImpl = async (input: RequestInfo | URL) => {
  const url = String(input);
  if (url.endsWith("/v1/tiles/ds_wards.json")) return json(tilejson);
  return json({ id: "ds_wards", kind: "vector" });
};

async function show(response: string) {
  host = document.createElement("div");
  document.body.append(host);
  const library = geoLibrary();
  const errors: unknown[] = [];
  await act(async () => {
    createRoot(host!).render(
      createElement(GeoProvider, { endpoint: "http://geo.test", fetch: fetchImpl as typeof fetch }, createElement(Renderer, { response, library, onError: (e: unknown[]) => errors.push(...e) })),
    );
  });
  await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
  return { host: host!, errors };
}

const legendProps = `"Change in change_pct", "change", "%"`;

describe("VectorLayer and MapLegend through the Renderer", () => {
  it("draws a coloured layer and its legend on a map", async () => {
    const { host: h, errors } = await show(
      `v = VectorLayer("change", "ds_wards", "change_pct", "diverging", [-5, 0, 10, 20])\n` +
        `l = MapLegend(${legendProps})\n` +
        `root = GeoMap([0, 20], 3, "light", [v, l])`,
    );
    expect(errors).toEqual([]);
    expect(h.querySelector('[role="alert"]')).toBeNull();
    expect(h.textContent).toContain("Change in change_pct");
    expect(fake.maps[0]!.calls).toContain("addLayer change-fill");
  });

  it("draws a categorical layer when the skipped breaks and classes slots arrive as null", async () => {
    const { host: h, errors } = await show(
      `v = VectorLayer("wards", "ds_wards", "change_pct", "categorical", null, null, ["KE047A", "KE047B"])\n` +
        `root = GeoMap([0, 20], 3, "light", [v])`,
    );
    expect(errors).toEqual([]);
    expect(h.querySelector('[role="alert"]')).toBeNull();
    expect(fake.maps[0]!.calls).toContain("addLayer wards-fill");
  });

  it("shows the error and draws no layer when the dataset is a coordinate array", async () => {
    const { host: h, errors } = await show(
      `v = VectorLayer("change", [36.8, -1.3], "change_pct", "diverging", [-5, 0, 10])\n` +
        `root = GeoMap([0, 20], 3, "light", [v])`,
    );
    expect(errors.length + (h.querySelector('[role="alert"]') ? 1 : 0)).toBeGreaterThan(0);
    expect(fake.maps[0]?.calls.some((c) => c.startsWith("addLayer change") || c === "addSource")).toBe(false);
  });

  it("shows the error and draws no layer when the dataset is a bare ID without a prefix", async () => {
    const { host: h, errors } = await show(
      `v = VectorLayer("change", "wards", "change_pct", "diverging", [-5, 0, 10])\n` +
        `root = GeoMap([0, 20], 3, "light", [v])`,
    );
    expect(errors.length + (h.querySelector('[role="alert"]') ? 1 : 0)).toBeGreaterThan(0);
    expect(fake.maps[0]?.calls.some((c) => c.startsWith("addLayer change"))).toBe(false);
  });
});
