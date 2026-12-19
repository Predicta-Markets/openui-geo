// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

/** The part of a deck.gl layer these tests read. */
interface DeckLayer {
  props: {
    data: { length: number; attributes: Record<string, { value: unknown }> };
    pickable: boolean;
    beforeId?: string;
    onHover: (info: { index: number; x: number; y: number }) => void;
  };
}
const deck = vi.hoisted(() => ({ layers: [] as DeckLayer[] }));
/** The basemap has one label layer; MapLibre layers added by registrations are tracked by id. */
const ml = vi.hoisted(() => ({ drawn: new Set<string>(["basemap-labels"]) }));
vi.mock("maplibre-gl", () => ({
  Map: class {
    zoomIn = vi.fn();
    zoomOut = vi.fn();
    addControl = vi.fn();
    remove = vi.fn();
    getLayer = vi.fn((id: string) => (ml.drawn.has(id) ? { id } : undefined));
    addLayer = vi.fn((l: { id: string }) => void ml.drawn.add(l.id));
    removeLayer = vi.fn((id: string) => void ml.drawn.delete(id));
    moveLayer = vi.fn();
    getSource = vi.fn();
    addSource = vi.fn();
    removeSource = vi.fn();
    jumpTo = vi.fn();
    setStyle = vi.fn();
    once = vi.fn();
    // The style is already loaded in these tests, so `style.load` runs as soon as it is subscribed.
    on = vi.fn((ev: string, fn: () => void) => {
      if (ev === "style.load") fn();
    });
    off = vi.fn();
    getZoom = vi.fn(() => 2);
    getStyle = vi.fn(() => ({ layers: [{ id: "basemap-labels", type: "symbol" }] }));
  },
}));
vi.mock("@deck.gl/mapbox", () => ({
  MapboxOverlay: class {
    setProps(p: { layers: DeckLayer[] }) {
      deck.layers = p.layers;
    }
  },
}));

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import { HexLayer, decodeHexCells, HEX_RAMP } from "./HexLayer";
import { decodePoints } from "./arrow";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  deck.layers = [];
  ml.drawn = new Set(["basemap-labels"]);
  document.body.innerHTML = "";
});


/** Mount a map with one PointLayer. Returns the host and a root to unmount. */
async function mount(node: ReturnType<typeof createElement>, fetchImpl: typeof fetch) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(
      createElement(GeoProvider, { endpoint: "http://geo.test", fetch: fetchImpl }, createElement(GeoMap, null, node)),
    );
  });
  return { host, root };
}

const layer = () => deck.layers.at(-1);

/** Cell and count per point, computed with h3-js from the fixture's own coordinates. */
async function expectedCells(resolution: number) {
  const { latLngToCell } = await import("h3-js");
  const raw = readFileSync(join(__dirname, "..", "..", "..", "..", "testdata", "stages_sample.arrow"));
  const pd = await decodePoints(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength) as ArrayBuffer);
  const counts = new Map<string, number>();
  for (let k = 0; k < pd.length; k++) {
    const lon = pd.positions[2 * k]!;
    const lat = pd.positions[2 * k + 1]!;
    const cell = latLngToCell(lat, lon, resolution);
    counts.set(cell, (counts.get(cell) ?? 0) + 1);
  }
  return counts;
}

/** An Arrow response with exactly the two columns the aggregation returns: h3 and value. */
async function aggregatedResponse(resolution: number) {
  const arrow = await import("apache-arrow");
  const counts = await expectedCells(resolution);
  const cells = [...counts.keys()];
  const table = arrow.tableFromArrays({
    h3: cells,
    value: BigInt64Array.from(cells.map((c) => BigInt(counts.get(c)!))),
  });
  const bytes = arrow.tableToIPC(table, "stream");
  return new Response(bytes.slice().buffer as ArrayBuffer, {
    headers: { "content-type": "application/vnd.apache.arrow.stream" },
  });
}

describe("HexLayer", () => {
  it("aggregates the fixture points to resolution 8 cells and draws them with a legend", async () => {
    const expected = await expectedCells(8);
    const f = vi.fn(async () => aggregatedResponse(8));
    const { host } = await mount(createElement(HexLayer, { id: "h", dataset: "ds_stages_sample", resolution: 8 }), f as never);
    await vi.waitFor(() => expect(layer()?.props.data.length).toBe(expected.size));
    const drawn = layer()!.props.data as unknown as { h3: string; value: number }[];
    expect(drawn.reduce((n, c) => n + c.value, 0)).toBe(500);
    expect(drawn.every((c) => expected.get(c.h3) === c.value)).toBe(true);
    await vi.waitFor(() => expect(host.querySelector('[aria-label^="Legend:"]')).not.toBeNull());
    expect(host.querySelector('[aria-label^="Legend:"]')?.textContent).toContain("H3 resolution 8");
    expect(host.querySelector('[aria-label^="Legend:"]')?.textContent).toContain("Points per cell");
    expect(HEX_RAMP.length).toBe(5);
  });

  it("aggregates on the server: one POST with the GROUP BY SQL and no other data request", async () => {
    const f = vi.fn(async () => aggregatedResponse(8));
    await mount(createElement(HexLayer, { id: "h", dataset: "ds_stages_sample" }), f as never);
    await vi.waitFor(() => expect(layer()?.props.data.length).toBeGreaterThan(0));
    expect(f).toHaveBeenCalledTimes(1);
    const [url, init] = f.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("http://geo.test/v1/query");
    const body = JSON.parse(init.body as string);
    expect(body.sql).toContain("GROUP BY 1");
    expect(body.sql).toContain("h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), 8)");
    expect(body.datasets).toEqual(["ds_stages_sample"]);
    expect(body.format).toBe("arrow");
  });

  it("answers an over-limit JSON result with an error that suggests a lower resolution", async () => {
    const f = vi.fn(async () => new Response(JSON.stringify({ rows: [{ h3: "x", value: 1 }] }), { headers: { "content-type": "application/json" } }));
    const { host } = await mount(createElement(HexLayer, { id: "h", query: "SELECT * FROM ds_stages_sample" }), f as never);
    await vi.waitFor(() => expect(host.textContent).toContain("lower resolution"));
    expect(host.textContent).toContain("row limit");
    expect(layer()?.props.data.length ?? 0).toBe(0);
  });

  it("rejects a resolution outside 4 to 10 without sending a request", async () => {
    const f = vi.fn(async () => aggregatedResponse(8));
    const { host } = await mount(createElement(HexLayer, { id: "h", dataset: "ds_stages_sample", resolution: 11 }), f as never);
    await vi.waitFor(() => expect(host.textContent).toContain("resolution must be a whole number from 4 to 10"));
    expect(f).not.toHaveBeenCalled();
  });

  it("reads only the h3 and value columns and rejects a result without them", () => {
    expect(() => decodeHexCells({ h3: ["a"] })).toThrow(/h3 and value/);
    expect(decodeHexCells({ h3: ["a", "b"], value: [2n, null] })).toEqual([
      { h3: "a", value: 2 },
      { h3: "b", value: NaN },
    ]);
  });
});
