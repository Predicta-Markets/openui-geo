// @vitest-environment jsdom
// GeoMap with VectorLayer and a stateful fake MapLibre map: it records which sources and layers
// GeoMap adds, removes and moves, so the apply rules can be checked directly.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    calls: string[] = [];
    /** Layer ids, bottom to top. */
    layers: string[] = [];
    /** The `style.load` callback GeoMap registered after its last setStyle. */
    styleLoad?: () => void;
    /** The spec each layer was added with, by id. */
    specs = new Map<string, { paint?: Record<string, unknown> }>();
    sources = new Map<string, unknown>();
    constructor() {
      maps.push(this);
    }
    addControl() {}
    remove() {}
    jumpTo() {}
    once(ev: string, fn: () => void) {
      if (ev === "style.load") this.styleLoad = fn;
    }
    /** As MapLibre does: a new style drops every custom layer and source. */
    setStyle() {
      this.calls.push("setStyle");
      this.layers = [];
      this.sources.clear();
    }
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
    removeSource(id: string) {
      this.calls.push(`removeSource ${id}`);
      this.sources.delete(id);
    }
    addLayer(spec: { id: string; paint?: Record<string, unknown> }, before?: string) {
      this.calls.push(`addLayer ${spec.id}`);
      this.specs.set(spec.id, spec);
      const at = before ? this.layers.indexOf(before) : -1;
      if (at < 0) this.layers.push(spec.id);
      else this.layers.splice(at, 0, spec.id);
    }
    removeLayer(id: string) {
      this.calls.push(`removeLayer ${id}`);
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer(id: string, before?: string) {
      this.calls.push(`moveLayer ${id} ${before ?? "top"}`);
      this.layers = this.layers.filter((l) => l !== id);
      const at = before ? this.layers.indexOf(before) : -1;
      if (at < 0) this.layers.push(id);
      else this.layers.splice(at, 0, id);
    }
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import { useLayerMeta, useRegisterLayer, useReportLayerStatus, type LayerStatus } from "./layer-registry";
import { VectorLayer, type VectorLayerMeta, type VectorLayerProps } from "./VectorLayer";

const tilejson = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8"));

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

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

const dataset = (kind: string) => ({ id: "ds_wards", name: "Wards", kind });

/** Reads the vector layer's legend meta, as MapLegend will. */
let seenMeta: VectorLayerMeta | undefined;
function MetaProbe() {
  seenMeta = useLayerMeta<VectorLayerMeta>("change");
  return null;
}

/** Base layer: a background drawn beneath or above the vector layer, with a controllable status. */
function Base({ order, status }: { order?: number; status?: LayerStatus["status"] }) {
  useRegisterLayer({
    id: "base",
    kind: "maplibre",
    order,
    create: () => ({ id: "base", type: "background", paint: { "background-color": "#ffffff" } }),
  });
  useReportLayerStatus("base", status ? { status } : undefined);
  return null;
}

interface Harness {
  vector?: Partial<VectorLayerProps> | null;
  basemap?: string;
  base?: { order?: number; status?: LayerStatus["status"] };
  kind?: string;
  gate?: Promise<void>;
  /** Holds the dataset record back until it resolves. */
  datasetGate?: Promise<void>;
}

const BASE_VECTOR: VectorLayerProps = {
  id: "change",
  dataset: "ds_wards",
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};

function fetchImpl(kind: string, gate?: Promise<void>, datasetGate?: Promise<void>) {
  return async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith("/v1/datasets/ds_wards")) {
      if (datasetGate) await datasetGate;
      return json(dataset(kind));
    }
    if (url.endsWith("/v1/tiles/ds_wards.json")) {
      if (gate) await gate;
      return json(tilejson);
    }
    return json({ error: { code: "not_found", message: "no" } }, 404);
  };
}

type FakeMapLike = (typeof fake.maps)[number];

async function render(h: Harness): Promise<FakeMapLike> {
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(tree(h));
  });
  await flush();
  return fake.maps[fake.maps.length - 1]!;
}

async function update(h: Harness): Promise<void> {
  await act(async () => {
    root!.render(tree(h));
  });
  await flush();
}

function tree(h: Harness) {
  const children = [
    h.vector === null
      ? undefined
      : createElement(VectorLayer, { key: "vector", ...BASE_VECTOR, ...h.vector } as VectorLayerProps),
    createElement(Base, { key: "base", ...h.base }),
    createElement(MetaProbe, { key: "meta" }),
  ];
  return createElement(
    GeoProvider,
    { endpoint: "http://geo.test", fetch: fetchImpl(h.kind ?? "vector", h.gate, h.datasetGate) as typeof fetch },
    createElement(GeoMap, { basemap: h.basemap }, ...children),
  );
}

const flush = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));
const adds = (calls: string[], id: string) => calls.filter((c) => c === `addLayer ${id}`).length;

describe("GeoMap with VectorLayer", () => {
  it("adds the vector source and its three layers once the TileJSON resolves, not before", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const map = await render({ gate });
    expect(map.calls).not.toContain("addLayer change-fill");
    expect(map.calls).not.toContain("addSource change");
    await act(async () => release());
    await flush();
    expect(map.calls).toContain("addSource change");
    // Bottom to top: the vector layer's three layers, then the layer registered after it.
    expect(map.layers).toEqual(["change-fill", "change-line", "change-highlight", "base"]);
    expect(seenMeta).toMatchObject({ colorBy: "change_pct", projected: false });
  });

  it("draws an observed dataset whose record arrives after the TileJSON", async () => {
    let release!: () => void;
    const datasetGate = new Promise<void>((r) => (release = r));
    const map = await render({ datasetGate });
    expect(map.calls).not.toContain("addLayer change-fill");
    await act(async () => release());
    await flush();
    expect(map.calls).toContain("addSource change");
    expect(map.layers).toEqual(["change-fill", "change-line", "change-highlight", "base"]);
    expect(map.specs.get("change-line")?.paint).toMatchObject({ "line-color": "#ffffff" });
  });

  it("does not remove or re-add the vector layer when another layer's status changes", async () => {
    const map = await render({ base: { status: "loading" } });
    const before = map.calls.length;
    await update({ base: { status: "ready" } });
    const changed = map.calls.slice(before);
    expect(changed.some((c) => /^(add|remove)Source change$/.test(c))).toBe(false);
    expect(changed.some((c) => /^(add|remove)Layer change-/.test(c))).toBe(false);
  });

  it("removes its layers on an error status and adds them back when it recovers", async () => {
    const map = await render({});
    expect(map.layers).toContain("change-fill");
    await update({ vector: { colorBy: "ghost" } });
    expect(map.layers.some((l) => l.startsWith("change-"))).toBe(false);
    expect(map.sources.has("change")).toBe(false);
    await update({ vector: { colorBy: "change_pct" } });
    expect(map.layers).toContain("change-fill");
    expect(map.sources.has("change")).toBe(true);
  });

  it("rebuilds the layers when a prop that changes the drawing changes", async () => {
    const map = await render({});
    expect(adds(map.calls, "change-fill")).toBe(1);
    await update({ vector: { colorBy: "pop" } });
    expect(adds(map.calls, "change-fill")).toBe(2);
    expect(map.calls).toContain("removeLayer change-fill");
  });

  it("moves its layers when the stack changes, without re-adding them", async () => {
    const map = await render({});
    expect(map.layers.indexOf("change-fill")).toBeLessThan(map.layers.indexOf("base"));
    const before = map.calls.length;
    await update({ base: { order: -1 } });
    const changed = map.calls.slice(before);
    expect(changed).toContain("moveLayer change-fill top");
    expect(changed.some((c) => /^addSource change$/.test(c))).toBe(false);
    expect(changed.some((c) => /^addLayer change-/.test(c))).toBe(false);
    expect(map.layers.indexOf("change-fill")).toBeGreaterThan(map.layers.indexOf("base"));
  });

  it("removes its layers and source when the VectorLayer leaves the map", async () => {
    const map = await render({});
    await update({ vector: null });
    expect(map.layers.some((l) => l.startsWith("change-"))).toBe(false);
    expect(map.sources.has("change")).toBe(false);
    expect(map.layers).toEqual(["base"]);
  });

  it("draws its source and layers again once, after a basemap change, and not on later status changes", async () => {
    const map = await render({ base: { status: "ready" } });
    expect(adds(map.calls, "change-fill")).toBe(1);
    await update({ base: { status: "ready" }, basemap: "dark" });
    expect(map.calls).toContain("setStyle");
    // The style has not loaded yet: nothing is drawn into it.
    expect(map.layers).toEqual([]);
    await act(async () => map.styleLoad?.());
    await flush();
    expect(map.layers).toEqual(["change-fill", "change-line", "change-highlight", "base"]);
    expect(adds(map.calls, "change-fill")).toBe(2);
    expect(map.calls.filter((c) => c === "addSource change")).toHaveLength(2);
    const before = map.calls.length;
    await update({ base: { status: "loading" }, basemap: "dark" });
    expect(map.calls.slice(before).some((c) => /(add|remove)(Source|Layer) change/.test(c))).toBe(false);
  });

  it("gives a projection dataset a dashed outline and the Projected meta, with no prop set", async () => {
    const map = await render({ kind: "projection" });
    expect(map.specs.get("change-line")?.paint).toMatchObject({ "line-dasharray": [2, 2] });
    expect(map.specs.get("change-fill")).toBeDefined();
    expect(seenMeta).toMatchObject({ colorBy: "change_pct", projected: true });
    expect(seenMeta?.scale.kind).toBe("diverging");
  });
});
