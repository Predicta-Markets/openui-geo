// @vitest-environment jsdom
// A recorded fake-model transcript. The model is offered run_sql, calls it, the host forwards the
// call to geo-server and returns the result, then the model's OpenUI Lang renders a map. geo-server
// answers from the recorded result in testdata/llm/run_sql_inline.json (checked by the Rust test
// canned_run_sql_result_matches_the_fixture). No model and no network are used.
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

import { getGeoTools } from "../../src/core/llm";
import { GeoProvider } from "../../src/core/provider";
import { geoLibrary } from "../../src/openui/index";

const root = join(__dirname, "../../../../testdata");
const recorded = JSON.parse(readFileSync(join(root, "llm/run_sql_inline.json"), "utf8")) as Record<string, unknown>;
const tilejson = JSON.parse(readFileSync(join(root, "tilejson/wards_change.json"), "utf8"));

const ENDPOINT = "https://geo.test";
const TOKEN = "tok-levdex";
const SQL = "SELECT pcode, ward_name, geometry FROM ds_wards ORDER BY pcode LIMIT 3";

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

/** geo-server as the transcript sees it: the tool list, the executor, the tile and dataset routes. */
const geoFetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
  const url = String(input);
  if (url.endsWith("/v1/llm/tools?format=openai")) {
    return json([{ type: "function", function: { name: "run_sql", description: "", parameters: {} } }]);
  }
  if (url.endsWith("/v1/llm/tools/run_sql") && init?.method === "POST") {
    return json(recorded);
  }
  if (url.endsWith("/v1/tiles/ds_wards.json")) return json(tilejson);
  return json({ id: "ds_wards", kind: "vector" });
});

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let host: HTMLDivElement | undefined;
afterEach(() => {
  host?.remove();
  fake.maps.length = 0;
  geoFetch.mockClear();
});

// The model's canned answer after the tool result: a diverging map of wards with a legend. The
// colour column is numeric, as the tile metadata (testdata/tilejson/wards_change.json) lists it.
const RESPONSE =
  `w = VectorLayer("wards", "ds_wards", "change_pct", "diverging", [-5, 0, 10, 20])\n` +
  `l = MapLegend("Change in change_pct", "wards", "%")\n` +
  `root = GeoMap([36.9, -1.3], 9, "light", [w, l])`;

describe("fake-model transcript: run_sql, then a map", () => {
  it("offers run_sql, forwards the call, and renders the map the model writes from the result", async () => {
    // 1. The host asks for the tool definitions and offers them to the model.
    const tools = await getGeoTools(ENDPOINT, "openai", { token: TOKEN, fetch: geoFetch as unknown as typeof fetch });
    expect(tools.map((t) => t.function.name)).toContain("run_sql");

    // 2. The model calls run_sql; the host forwards the arguments to geo-server with its token.
    const res = await geoFetch(`${ENDPOINT}/v1/llm/tools/run_sql`, {
      method: "POST",
      headers: { Authorization: `Bearer ${TOKEN}`, "content-type": "application/json" },
      body: JSON.stringify({ sql: SQL }),
    });
    const result = (await res.json()) as { kind: string; rows: Record<string, unknown>[]; geometry_columns_left_out: string[] };
    expect(result).toEqual(recorded);
    expect(result.kind).toBe("rows");
    expect(result.geometry_columns_left_out).toEqual(["geometry"]);
    expect(result.rows.every((r) => !("geometry" in r))).toBe(true);

    // 3. The model's OpenUI Lang renders the map through the existing renderer.
    host = document.createElement("div");
    document.body.append(host);
    const errors: unknown[] = [];
    await act(async () => {
      createRoot(host!).render(
        createElement(
          GeoProvider,
          { endpoint: ENDPOINT, token: TOKEN, fetch: geoFetch as unknown as typeof fetch },
          createElement(Renderer, {
            response: RESPONSE,
            library: geoLibrary(),
            onError: (e: unknown[]) => errors.push(...e),
          }),
        ),
      );
    });
    await act(async () => new Promise<void>((r) => setTimeout(r, 0)));
    expect(errors).toEqual([]);
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(fake.maps[0]!.calls).toContain("addLayer wards-fill");
    expect(host.textContent).toContain("Change in change_pct");
  });
});
