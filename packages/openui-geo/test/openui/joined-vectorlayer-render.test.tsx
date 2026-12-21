// @vitest-environment jsdom
// Criterion 3 of OUG-43: a spatial-join output drawn on a map. The canned program (the host app's
// joinOutput module, the same text an eval page is given) goes through the real geoComponents and
// the Renderer, with a recording fake map and a fake geo-server. This is a mocked render, not a browser.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { Renderer, createLibrary } from "@openuidev/react-lang";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    calls: string[] = [];
    layers: string[] = [];
    /** Layer specs by id, as GeoMap added them. */
    specs = new Map<string, { id: string; paint?: Record<string, unknown>; minzoom?: number; maxzoom?: number }>();
    /** Source specs by id. */
    sources = new Map<string, unknown>();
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
    getSource(id: string) {
      return this.sources.get(id);
    }
    addSource(id: string, spec: unknown) {
      this.calls.push(`addSource ${id}`);
      this.sources.set(id, spec);
    }
    removeSource() {}
    addLayer(spec: { id: string; paint?: Record<string, unknown>; minzoom?: number; maxzoom?: number }) {
      this.calls.push(`addLayer ${spec.id}`);
      this.specs.set(spec.id, spec);
      this.layers.push(spec.id);
    }
    removeLayer() {}
    moveLayer() {}
    getZoom() {
      return 9;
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
import { geoComponents } from "../../src/openui/index";
import { JOIN_DATASET_ID, JOIN_OUTPUT_PROGRAM } from "../../../../examples/host-app/src/eval/joinOutput";

const REFERENCE = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/stages_wards_join_reference.json"), "utf8")) as {
  per_ward: Record<string, number>;
};
const WARDS = "bnd_ke_adm3_2022";

const library = createLibrary({ components: geoComponents, root: "GeoMap" });

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

/** Every request the fake geo-server saw, as `METHOD url`. */
let requests: string[] = [];
const fetchImpl = async (input: RequestInfo | URL, init?: RequestInit) => {
  const url = String(input);
  requests.push(`${init?.method ?? "GET"} ${url}`);
  if (url.endsWith("/v1/boundaries")) {
    return json({
      boundaries: [
        { id: WARDS, brief: "", min_zoom: 8, max_zoom: 12, code_field: "pcode", name_field: "ward_name", parent: null, vintage: "2022", level_title: "Wards" },
      ],
    });
  }
  if (url.endsWith(`/v1/datasets/${JOIN_DATASET_ID}`)) {
    return json({ id: JOIN_DATASET_ID, name: "Stages by ward", kind: "table", geometry_ref: { boundary: WARDS, join_key: "pcode" } });
  }
  if (url.endsWith(`/v1/tiles/${WARDS}.json`)) {
    return json({ tiles: ["http://tiles.test/{z}/{x}/{y}.pbf"], vector_layers: [{ id: "boundary", fields: { pcode: "String", ward_name: "String" } }] });
  }
  if (url.endsWith("/v1/query")) {
    const sql = JSON.parse(String(init?.body)).sql as string;
    if (sql.includes(JOIN_DATASET_ID)) {
      return json({ rows: Object.entries(REFERENCE.per_ward).map(([pcode, point_count]) => ({ pcode, point_count })) });
    }
  }
  return json({ error: { code: "not_found", message: "no" } }, 404);
};

let host: HTMLDivElement | undefined;
let root: ReturnType<typeof createRoot> | undefined;
beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  host?.remove();
  host = undefined;
  fake.maps.length = 0;
  requests = [];
});

/** Renders the program and lets the chained loads (catalog, dataset, TileJSON, rows) finish. */
async function show(response: string) {
  host = document.createElement("div");
  document.body.append(host);
  const errors: unknown[] = [];
  root = createRoot(host);
  await act(async () => {
    root!.render(
      createElement(GeoProvider, { endpoint: "http://geo.test", fetch: fetchImpl as typeof fetch }, createElement(Renderer, { response, library, onError: (e: unknown[]) => errors.push(...e) })),
    );
  });
  for (let i = 0; i < 12; i++) await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
  return { host: host!, errors, map: fake.maps[0]! };
}

describe("criterion 3: a spatial-join output drawn on a map", () => {
  it("the canned program renders with no error and no alert", async () => {
    const { host: h, errors } = await show(JOIN_OUTPUT_PROGRAM);
    expect(errors).toEqual([]);
    expect(h.querySelector('[role="alert"]')).toBeNull();
  });

  it("draws the ward boundary, not the dataset's own tiles, and reads its rows", async () => {
    const { map } = await show(JOIN_OUTPUT_PROGRAM);
    expect(requests.some((r) => r.includes(`/v1/tiles/${JOIN_DATASET_ID}`))).toBe(false);
    expect(requests).toContain(`GET http://geo.test/v1/tiles/${WARDS}.json`);
    expect(requests.some((r) => r.startsWith("POST") && r.endsWith("/v1/query"))).toBe(true);
    expect(map.calls).toContain("addSource joined-L0");
    expect(map.calls).toContain("addLayer joined-L0-fill");
  });

  it("colours all 12 reference wards by their counts, and the legend shows the layer's title", async () => {
    const { host: h, map } = await show(JOIN_OUTPUT_PROGRAM);
    const fill = map.specs.get("joined-L0-fill")?.paint?.["fill-color"] as unknown[];
    expect(fill[0]).toBe("match");
    const codes = fill.slice(2, -1).filter((_, i) => i % 2 === 0) as string[];
    expect([...codes].sort()).toEqual(Object.keys(REFERENCE.per_ward).sort());
    expect(h.querySelector('[role="region"][aria-label="Stages by ward"]')).not.toBeNull();
  });
});
