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
    onHover: (info: { index: number; x: number; y: number }) => void;
  };
}
const deck = vi.hoisted(() => ({ layers: [] as DeckLayer[] }));
vi.mock("maplibre-gl", () => ({
  Map: class {
    zoomIn = vi.fn();
    zoomOut = vi.fn();
    addControl = vi.fn();
    remove = vi.fn();
    getLayer = vi.fn();
    jumpTo = vi.fn();
    setStyle = vi.fn();
    once = vi.fn();
    on = vi.fn();
    off = vi.fn();
    getZoom = vi.fn(() => 2);
    getStyle = vi.fn(() => ({ layers: [] }));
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
import { PointLayer, pointSource } from "./PointLayer";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  deck.layers = [];
  document.body.innerHTML = "";
});

const fixture = (name: string) => {
  const b = readFileSync(join(__dirname, "..", "..", "..", "..", "testdata", name));
  return new Response(b, { headers: { "content-type": "application/vnd.apache.arrow.stream" } });
};
const jsonError = (code: string, message: string) =>
  new Response(JSON.stringify({ error: { code, message } }), { status: 400, headers: { "content-type": "application/json" } });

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

describe("PointLayer", () => {
  it("draws 500 fixture points from a dataset", async () => {
    const f = vi.fn(async () => fixture("stages_sample.arrow"));
    await mount(createElement(PointLayer, { id: "p", dataset: "ds_stages_sample", radiusBy: "registrations" }), f as never);
    await vi.waitFor(() => expect(layer()?.props.data.length).toBe(500));
    expect(layer()!.props.data.attributes.getPosition!.value).toBeInstanceOf(Float32Array);
    const body = JSON.parse((f.mock.calls[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body).toEqual({ sql: "SELECT * FROM ds_stages_sample", datasets: ["ds_stages_sample"], format: "arrow" });
  });

  it("draws the WHERE subset from a query, and sends the SQL as given", async () => {
    const sql = "SELECT * FROM ds_stages_sample WHERE registrations > 100";
    const f = vi.fn(async () => fixture("stages_sample_where_registrations_gt_100.arrow"));
    await mount(createElement(PointLayer, { id: "p", query: sql }), f as never);
    await vi.waitFor(() => expect(layer()?.props.data.length).toBe(365));
    const body = JSON.parse((f.mock.calls[0] as unknown as [string, RequestInit])[1].body as string);
    expect(body).toEqual({ sql, format: "arrow" });
  });

  it("shows the size legend only when radiusBy is set", async () => {
    const f = vi.fn(async () => fixture("stages_sample.arrow"));
    const { host } = await mount(createElement(PointLayer, { id: "p", dataset: "ds_stages_sample" }), f as never);
    await vi.waitFor(() => expect(layer()?.props.data.length).toBe(500));
    expect(host.querySelector('[aria-label^="Size key"]')).toBeNull();
  });

  it("shows the size legend with three circles when radiusBy is set", async () => {
    const f = vi.fn(async () => fixture("stages_sample.arrow"));
    const { host } = await mount(
      createElement(PointLayer, { id: "p", dataset: "ds_stages_sample", radiusBy: "registrations" }),
      f as never,
    );
    await vi.waitFor(() => expect(host.querySelector('[aria-label^="Size key"]')).not.toBeNull());
    expect(host.querySelectorAll('[aria-label^="Size key"] circle').length).toBe(3);
  });

  it("reads tooltip values for the picked point from the vector", async () => {
    const f = vi.fn(async () => fixture("stages_sample.arrow"));
    const { host } = await mount(
      createElement(PointLayer, { id: "p", dataset: "ds_stages_sample", tooltip: ["stage_id", "registrations"] }),
      f as never,
    );
    await vi.waitFor(() => expect(layer()?.props.data.length).toBe(500));
    expect(layer()!.props.pickable).toBe(true);
    act(() => layer()!.props.onHover({ index: 0, x: 10, y: 20 }));
    const tip = host.querySelector('[role="tooltip"]');
    expect(tip?.textContent).toContain("S0001");
    expect(tip?.textContent).toMatch(/registrations: \d+/);
  });

  it("rebuilds the deck layer when radiusRange or tooltip change after loading", async () => {
    const f = vi.fn(async () => fixture("stages_sample.arrow"));
    const props = { id: "p", dataset: "ds_stages_sample", radiusBy: "registrations" };
    const tree = (extra: object) =>
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: f as never },
        createElement(GeoMap, null, createElement(PointLayer, { ...props, ...extra })),
      );
    const { root } = await mount(createElement(PointLayer, props), f as never);
    await vi.waitFor(() => expect(layer()?.props.data.length).toBe(500));
    const radii = () => Array.from(layer()!.props.data.attributes.getRadius!.value as Float32Array);
    const before = radii();
    expect(Math.max(...before)).toBeLessThanOrEqual(16);
    expect(layer()!.props.pickable).toBe(false);

    await act(async () => root.render(tree({ radiusRange: [40, 80], tooltip: ["stage_id"] })));
    const after = radii();
    expect(Math.min(...after)).toBeGreaterThanOrEqual(40);
    expect(after).not.toEqual(before);
    expect(layer()!.props.pickable).toBe(true);
    expect(f).toHaveBeenCalledTimes(1);
  });

  it("reports loading, then a server error inline", async () => {
    const f = vi.fn(async () => jsonError("query_rejected", "Only SELECT is allowed"));
    const { host } = await mount(createElement(PointLayer, { id: "p", query: "DELETE FROM x" }), f as never);
    await vi.waitFor(() => expect(host.textContent).toContain("Only SELECT is allowed"));
  });

  it("reports a dataset ID that is not valid, without sending a request", async () => {
    const f = vi.fn(async () => fixture("stages_sample.arrow"));
    const { host } = await mount(createElement(PointLayer, { id: "p", dataset: "wards" }), f as never);
    await vi.waitFor(() => expect(host.textContent).toContain("is not a dataset ID"));
    expect(f).not.toHaveBeenCalled();
  });

  it("needs exactly one of dataset or query", () => {
    expect(() => pointSource(undefined, undefined)).toThrow(/exactly one/);
    expect(() => pointSource("ds_a", "SELECT 1")).toThrow(/exactly one/);
    expect(pointSource("ds_a", undefined)).toEqual({ sql: "SELECT * FROM ds_a", datasets: ["ds_a"] });
  });
});
