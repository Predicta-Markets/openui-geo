// @vitest-environment jsdom
// GeoMap with VectorLayer and a stateful fake MapLibre map: it records which sources and layers
// GeoMap adds, removes and moves, so the apply rules can be checked directly.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { Bool, Int32, Table, tableToIPC, vectorFromArray } from "apache-arrow";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  /** Basemap symbol layer ids the next fake map starts with; a test sets it before rendering. */
  const basemap = { labels: [] as string[] };
  class FakeMap {
    calls: string[] = [];
    /** Layer ids, bottom to top. */
    layers: string[] = [];
    /** The `style.load` callback GeoMap registered after its last setStyle. */
    styleLoad?: () => void;
    /** Listeners added with `on("style.load")`; they stay across setStyle, as MapLibre's do. */
    loadListeners: (() => void)[] = [];
    zoom = 2;
    layout = new Map<string, Record<string, unknown>>();
    zoomRange = new Map<string, [number, number]>();
    /** The spec each layer was added with, by id. */
    specs = new Map<string, { id: string; layout?: Record<string, unknown>; paint?: Record<string, unknown>; filter?: unknown }>();
    sources = new Map<string, unknown>();
    constructor() {
      maps.push(this);
      this.layers = [...basemap.labels];
    }
    addControl() {}
    remove() {}
    jumpTo() {}
    once(ev: string, fn: () => void) {
      if (ev === "style.load") this.styleLoad = fn;
    }
    /** As MapLibre does: every style.load listener runs, then the one-off callback. */
    loadStyle() {
      this.loadListeners.forEach((fn) => fn());
      this.styleLoad?.();
    }
    getStyle() {
      return { layers: basemap.labels.map((id) => ({ id, type: "symbol" })) };
    }
    getZoom() {
      return this.zoom;
    }
    /** As MapLibre does: a new style drops every custom layer and source. */
    setStyle() {
      this.calls.push("setStyle");
      this.layers = [...basemap.labels];
      this.sources.clear();
    }
    zoomIn() {}
    zoomOut() {}
    on(ev: string, fn: () => void) {
      if (ev === "style.load") this.loadListeners.push(fn);
    }
    off() {}
    setFilter(id: string, filter: unknown) {
      this.calls.push(`setFilter ${id}`);
      const spec = this.specs.get(id) as { filter?: unknown } | undefined;
      if (spec) spec.filter = filter ?? undefined;
    }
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
    addLayer(spec: { id: string; layout?: Record<string, unknown>; paint?: Record<string, unknown>; filter?: unknown }, before?: string) {
      this.calls.push(`addLayer ${spec.id}`);
      this.specs.set(spec.id, spec);
      this.layout.set(spec.id, { ...spec.layout });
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
    setLayoutProperty(id: string, name: string, value: unknown) {
      this.calls.push(`setLayoutProperty ${id} ${name}`);
      this.layout.set(id, { ...this.layout.get(id), [name]: value });
    }
    setPaintProperty(id: string, name: string, value: unknown) {
      this.calls.push(`setPaintProperty ${id} ${name}`);
      const spec = this.specs.get(id);
      if (spec) spec.paint = { ...spec.paint, [name]: value };
    }
    setLayerZoomRange(id: string, min: number, max: number) {
      this.calls.push(`setLayerZoomRange ${id}`);
      this.zoomRange.set(id, [min, max]);
    }
  }
  return { maps, FakeMap, basemap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import {
  useGeoMapContext,
  useLayerMeta,
  useRegisterLayer,
  useReportLayerStatus,
  type LayerRegistry,
  type LayerStatus,
  type LayerStyle,
} from "./layer-registry";
import { LABEL_METADATA } from "./layer-style";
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
  fake.basemap.labels = [];
  requests = [];
  registry = undefined;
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
function Base({ order, status, style }: { order?: number; status?: LayerStatus["status"]; style?: LayerStyle }) {
  useRegisterLayer({
    id: "base",
    kind: "maplibre",
    order,
    style,
    // A fixed version: the background never changes, so a rebuild of it would be noise here.
    version: "static",
    create: () => ({ id: "base", type: "background", paint: { "background-color": "#ffffff" } }),
  });
  useReportLayerStatus("base", status ? { status } : undefined);
  return null;
}

interface Harness {
  vector?: Partial<VectorLayerProps> | null;
  basemap?: string;
  /** Basemap symbol layer ids present before the map draws (the labels). */
  labels?: string[];
  base?: { order?: number; status?: LayerStatus["status"]; style?: LayerStyle };
  kind?: string;
  gate?: Promise<void>;
  /** Holds the dataset record back until it resolves. */
  datasetGate?: Promise<void>;
  /** The projection's periods, or "fail" for a query the server rejects. Undefined: rejected too. */
  projection?: PeriodRow[] | "fail";
  /** The TileJSON the fake server returns for the vector dataset. */
  tiles?: unknown;
}

const BASE_VECTOR: VectorLayerProps = {
  id: "change",
  dataset: "ds_wards",
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};

/** Every request the fake geo-server saw, so a test can assert none was made. */
let requests: string[] = [];
let registry: LayerRegistry | undefined;
function Probe() {
  registry = useGeoMapContext().registry;
  return null;
}

/** One period of a projection's periods query: the rows the fixture's `is_projected` column gives. */
type PeriodRow = { period: number; is_projected: boolean };

/** The Arrow answer to the periods query, one row per period. */
function periodsArrow(rows: PeriodRow[]): Uint8Array {
  const table = new Table({
    period: vectorFromArray(rows.map((r) => r.period), new Int32()),
    is_projected: vectorFromArray(rows.map((r) => r.is_projected), new Bool()),
  });
  return tableToIPC(table, "stream");
}

function fetchImpl(kind: string, gate?: Promise<void>, datasetGate?: Promise<void>, projection?: Harness["projection"], tiles: unknown = tilejson) {
  return async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    requests.push(url);
    if (url.endsWith("/v1/datasets/proj_wards")) {
      return json({ id: "proj_wards", name: "Wards 2030", kind: "projection", geometry_ref: "ds_wards" });
    }
    if (url.endsWith("/v1/tiles/proj_wards.json")) return json(tiles);
    if (url.endsWith("/v1/query")) {
      const req = JSON.parse(String(init?.body)) as { sql: string };
      // Only the projection's periods query is answered; the mock server rejects anything else.
      if (!req.sql.includes("proj_wards") || projection === undefined || projection === "fail") {
        return json({ error: { code: "query_rejected", message: "This projection can't be read yet" } }, 400);
      }
      const bytes = periodsArrow(projection);
      const body = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
      return new Response(body, { headers: { "content-type": "application/vnd.apache.arrow.stream" } });
    }
    if (url.endsWith("/v1/datasets/ds_wards")) {
      if (datasetGate) await datasetGate;
      return json(dataset(kind));
    }
    if (url.endsWith("/v1/tiles/ds_wards.json")) {
      if (gate) await gate;
      return json(tiles);
    }
    return json({ error: { code: "not_found", message: "no" } }, 404);
  };
}

type FakeMapLike = (typeof fake.maps)[number];

async function render(h: Harness): Promise<FakeMapLike> {
  fake.basemap.labels = h.labels ?? [];
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(tree(h));
  });
  // MapLibre emits style.load once the style is in; GeoMap reads the basemap's labels then.
  await act(async () => fake.maps[fake.maps.length - 1]!.loadStyle());
  await settle();
  return fake.maps[fake.maps.length - 1]!;
}

async function update(h: Harness): Promise<void> {
  await act(async () => {
    root!.render(tree(h));
  });
  await settle();
}

function tree(h: Harness) {
  const children = [
    h.vector === null
      ? undefined
      : createElement(VectorLayer, { key: "vector", ...BASE_VECTOR, ...h.vector } as VectorLayerProps),
    createElement(Base, { key: "base", ...h.base }),
    createElement(MetaProbe, { key: "meta" }),
    createElement(Probe, { key: "probe" }),
  ];
  return createElement(
    GeoProvider,
    { endpoint: "http://geo.test", fetch: fetchImpl(h.kind ?? "vector", h.gate, h.datasetGate, h.projection, h.tiles) as typeof fetch },
    createElement(GeoMap, { basemap: h.basemap }, ...children),
  );
}

const flush = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));
/**
 * Lets the chained loads finish. The dataset record comes before the tiles (a VectorLayer asks for
 * its tiles only once it knows the dataset is not a keyed table), so a load takes more than one turn.
 */
const settle = async () => {
  for (let i = 0; i < 12; i++) await flush();
};
const adds = (calls: string[], id: string) => calls.filter((c) => c === `addLayer ${id}`).length;
/** A layer's visibility as it was last added or set on the fake map. */
const visibilityOf = (map: FakeMapLike, id: string) => map.layout.get(id)?.visibility;
/** Calls that rebuild or remove a source or layer. A toggle, fade or reorder must make none. */
const rebuilds = (calls: string[]) => calls.filter((c) => /^(add|remove)(Source|Layer) /.test(c));

describe("GeoMap with VectorLayer", () => {
  it("adds the vector source and its three layers once the TileJSON resolves, not before", async () => {
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const map = await render({ gate });
    expect(map.calls).not.toContain("addLayer change-fill");
    expect(map.calls).not.toContain("addSource change");
    await act(async () => release());
    await settle();
    expect(map.calls).toContain("addSource change");
    // Bottom to top: the vector layer's three layers, then the layer registered after it.
    expect(map.layers).toEqual(["change-fill", "change-line", "change-highlight", "base"]);
    expect(seenMeta).toMatchObject({ colorBy: "change_pct", projected: false });
  });

  it("draws an observed dataset once its record arrives, and not before", async () => {
    let release!: () => void;
    const datasetGate = new Promise<void>((r) => (release = r));
    const map = await render({ datasetGate });
    expect(map.calls).not.toContain("addLayer change-fill");
    await act(async () => release());
    await settle();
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
    await act(async () => map.loadStyle());
    await settle();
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

describe("GeoMap shared layer props", () => {
  it("draws a beforeLabels layer under the basemap labels and the upper layer above them", async () => {
    const map = await render({ labels: ["basemap-labels"], base: { style: { beforeLabels: true } } });
    expect(map.layers).toEqual(["base", "basemap-labels", "change-fill", "change-line", "change-highlight"]);
  });

  it("keeps a beforeLabels layer in its band after a reorder and a style reload", async () => {
    const map = await render({ labels: ["basemap-labels"], base: { style: { beforeLabels: true } } });
    const before = [...map.layers];
    await act(async () => registry!.moveTo("base", 99));
    expect(map.layers).toEqual(before);
    await update({ basemap: "dark", labels: ["basemap-labels"], base: { style: { beforeLabels: true } } });
    await act(async () => map.loadStyle());
    await settle();
    expect(map.layers).toEqual(before);
  });

  it("falls back to the bottom of the upper band when the basemap has no labels", async () => {
    const map = await render({ base: { style: { beforeLabels: true } } });
    expect(map.layers).toEqual(["base", "change-fill", "change-line", "change-highlight"]);
  });

  it("draws a hidden, faded layer hidden and faded on its first draw", async () => {
    const map = await render({ vector: { visible: false, opacity: 0.5 } });
    expect(visibilityOf(map, "change-fill")).toBe("none");
    expect(map.specs.get("change-fill")?.paint).toMatchObject({ "fill-opacity": expect.closeTo(0.4) });
    expect(map.specs.get("change-line")?.paint).toMatchObject({ "line-opacity": 0.5 });
  });

  it("toggles, fades and reorders without a request, a rebuild or a new version", async () => {
    const map = await render({ base: { status: "ready" } });
    const version = registry!.entry("change")?.version;
    const fetched = requests.length;
    const calls = map.calls.length;

    await update({ vector: { visible: false }, base: { status: "ready" } });
    expect(map.calls.slice(calls)).toContain("setLayoutProperty change-fill visibility");
    expect(visibilityOf(map, "change-fill")).toBe("none");

    await update({ vector: { visible: true, opacity: 0.25 }, base: { status: "ready" } });
    expect(map.calls.slice(calls)).toEqual(expect.arrayContaining(["setPaintProperty change-fill fill-opacity", "setPaintProperty change-line line-opacity", "setPaintProperty change-highlight line-opacity"]));
    expect(map.specs.get("change-fill")?.paint).toBeDefined();
    expect(map.layout.get("change-fill")?.visibility).toBe("visible");

    await act(async () => registry!.moveTo("change", 1));
    expect(map.calls.slice(calls)).toContain("moveLayer change-fill top");

    expect(rebuilds(map.calls.slice(calls))).toEqual([]);
    expect(registry!.entry("change")?.version).toBe(version);
    expect(requests.length).toBe(fetched);
  });

  it("keeps a user-hidden layer hidden after a version change and a style reload", async () => {
    const map = await render({});
    await act(async () => registry!.setOverride("change", { visible: false }));
    expect(visibilityOf(map, "change-fill")).toBe("none");
    await update({ vector: { colorBy: "pop" } });
    expect(adds(map.calls, "change-fill")).toBe(2);
    expect(visibilityOf(map, "change-fill")).toBe("none");
    await update({ vector: { colorBy: "pop" }, basemap: "dark" });
    await act(async () => map.loadStyle());
    await settle();
    expect(visibilityOf(map, "change-fill")).toBe("none");
  });

  it("fades every layer of a VectorLayer bundle, not only the fill", async () => {
    const map = await render({});
    await update({ vector: { opacity: 0.5 } });
    expect(map.specs.get("change-fill")?.paint).toBeDefined();
    expect(map.calls).toEqual(expect.arrayContaining(["setPaintProperty change-fill fill-opacity", "setPaintProperty change-line line-opacity", "setPaintProperty change-highlight line-opacity"]));
  });

  describe("marked labels", () => {
    /** A layer with a fill and marked labels, as ChangeLayer draws them. */
    function Labelled({ beforeLabels }: { beforeLabels?: boolean }) {
      useRegisterLayer({
        id: "labelled",
        kind: "maplibre",
        version: "static",
        style: { beforeLabels },
        create: () => ({
          sources: {},
          layers: [
            { id: "labelled-fill", type: "background" },
            { id: "labelled-label", type: "symbol", metadata: LABEL_METADATA },
          ],
        }),
      });
      return null;
    }
    /** An overlay drawn above it, as UncertaintyLayer draws its hatch or fade. */
    function Overlay() {
      useRegisterLayer({ id: "overlay", kind: "maplibre", version: "static", create: () => ({ id: "overlay-fill", type: "background" }) });
      return null;
    }
    async function draw(children: React.ReactElement[]): Promise<FakeMapLike> {
      fake.basemap.labels = ["basemap-labels"];
      const host = document.createElement("div");
      document.body.append(host);
      root = createRoot(host);
      await act(async () => {
        root!.render(createElement(GeoMap, null, ...children, createElement(Probe, { key: "probe" })));
      });
      await act(async () => fake.maps[fake.maps.length - 1]!.loadStyle());
      await settle();
      return fake.maps[fake.maps.length - 1]!;
    }

    it("keeps a layer's marked labels above an overlay drawn over its fill", async () => {
      const map = await draw([createElement(Labelled, { key: "l" }), createElement(Overlay, { key: "o" })]);
      expect(map.layers).toEqual(["basemap-labels", "labelled-fill", "overlay-fill", "labelled-label"]);
    });

    it("keeps them on top after a reorder, and an overlay moved under the layer goes under its fill", async () => {
      const map = await draw([createElement(Labelled, { key: "l" }), createElement(Overlay, { key: "o" })]);
      await act(async () => registry!.moveTo("overlay", 0));
      expect(map.layers).toEqual(["basemap-labels", "overlay-fill", "labelled-fill", "labelled-label"]);
      await act(async () => registry!.moveTo("overlay", 1));
      expect(map.layers).toEqual(["basemap-labels", "labelled-fill", "overlay-fill", "labelled-label"]);
    });

    it("leaves the labels of a beforeLabels layer in the lower band", async () => {
      const map = await draw([createElement(Labelled, { key: "l", beforeLabels: true }), createElement(Overlay, { key: "o" })]);
      expect(map.layers).toEqual(["labelled-fill", "labelled-label", "basemap-labels", "overlay-fill"]);
    });

    it("moves nothing when only a status changes", async () => {
      const map = await draw([createElement(Labelled, { key: "l" }), createElement(Overlay, { key: "o" })]);
      map.calls = [];
      await act(async () => registry!.setStatus("overlay", { status: "ready" }));
      expect(map.calls.filter((c) => c.startsWith("moveLayer"))).toEqual([]);
    });
  });

  describe("period", () => {
    // The wards tiles plus a period column, as the projection tiles carry it.
    const withPeriod = {
      ...tilejson,
      vector_layers: [{ id: "wards", fields: { ...tilejson.vector_layers[0].fields, period: "String" } }],
    };
    const PERIOD_FILTER = ["==", ["to-string", ["get", "period"]], "2020"];

    it("applies a period in place: filters the fill, outline and highlight, and rebuilds nothing", async () => {
      const map = await render({ tiles: withPeriod });
      const calls = map.calls.length;
      const fetched = requests.length;

      await act(async () => registry!.setPeriod("ds_wards", { field: "period", value: "2020" }));
      await settle();

      const after = map.calls.slice(calls);
      expect(after).toEqual(expect.arrayContaining(["setFilter change-fill", "setFilter change-line", "setFilter change-highlight"]));
      expect(rebuilds(after)).toEqual([]);
      expect(requests.length).toBe(fetched);
      expect(map.specs.get("change-fill")?.filter).toEqual(PERIOD_FILTER);
      expect(map.specs.get("change-line")?.filter).toEqual(PERIOD_FILTER);
      expect(map.specs.get("change-highlight")?.filter).toEqual(["all", PERIOD_FILTER, ["==", ["literal", 1], 0]]);
    });

    it("keeps the model's own filter and requires both conditions", async () => {
      const map = await render({ tiles: withPeriod, vector: { filter: { column: "pop", op: "gt", value: 100 } } });
      await act(async () => registry!.setPeriod("ds_wards", { field: "period", value: "2020" }));
      await settle();
      expect(map.specs.get("change-fill")?.filter).toEqual(["all", PERIOD_FILTER, [">", ["get", "pop"], 100]]);
      expect(map.specs.get("change-line")?.filter).toEqual(["all", PERIOD_FILTER, [">", ["get", "pop"], 100]]);
    });

    it("returns the layers to unfiltered when the period is cleared", async () => {
      const map = await render({ tiles: withPeriod });
      await act(async () => registry!.setPeriod("ds_wards", { field: "period", value: "2020" }));
      await act(async () => registry!.setPeriod("ds_wards", undefined));
      await settle();
      expect(map.specs.get("change-fill")?.filter).toBeUndefined();
      expect(map.specs.get("change-line")?.filter).toBeUndefined();
    });

    it("shows the layer's error card when the tiles lack the period column", async () => {
      await render({});
      await act(async () => registry!.setPeriod("ds_wards", { field: "period", value: "2020" }));
      await settle();
      const status = registry!.statuses().get("change");
      expect(status?.status).toBe("error");
      expect(status?.error?.message).toContain('"period"');
    });

    it("does not change the layer's version when the period changes", async () => {
      await render({ tiles: withPeriod });
      const version = registry!.entry("change")?.version;
      await act(async () => registry!.setPeriod("ds_wards", { field: "period", value: "2021" }));
      await settle();
      expect(registry!.entry("change")?.version).toBe(version);
    });
  });
});

describe("VectorLayer on a projection", () => {
  // The projection's tiles carry the period column the TimeSlider filters on.
  const withPeriodColumn = {
    ...tilejson,
    vector_layers: [{ id: "wards", fields: { ...tilejson.vector_layers[0].fields, period: "String" } }],
  };
  const PROJECTION = { ...BASE_VECTOR, dataset: "proj_wards" };
  const mixed: PeriodRow[] = [
    ...[2019, 2020, 2021, 2022, 2023, 2024].map((period) => ({ period, is_projected: false })),
    ...[2025, 2026, 2027, 2028, 2029, 2030].map((period) => ({ period, is_projected: true })),
  ];
  const dashed = (map: FakeMapLike) => map.specs.get("change-line")?.paint?.["line-dasharray"] !== undefined;
  const setMapPeriod = async (period: number | undefined) => {
    await act(async () => registry!.setPeriod("proj_wards", period === undefined ? undefined : { field: "period", value: String(period) }));
    await settle();
  };

  it("still draws from the tiles when the periods query fails, with the kind rule and no error", async () => {
    const map = await render({ vector: PROJECTION, projection: "fail" });
    expect(map.layers).toContain("change-fill");
    expect(seenMeta).toMatchObject({ projected: true });
    expect(dashed(map)).toBe(true);
    expect(registry!.statuses().get("change")?.status).toBe("ready");
    expect(document.body.textContent).not.toContain("can't be read yet");
  });

  it("with the periods known and no map period, the latest period decides", async () => {
    const map = await render({ vector: PROJECTION, projection: [{ period: 2024, is_projected: false }] });
    // The kind is "projection", but the only period is observed, so the layer is not projected.
    expect(seenMeta).toMatchObject({ projected: false });
    expect(dashed(map)).toBe(false);
    expect(document.body.textContent).not.toContain("Projected");
  });

  it("an observed map period removes every projected mark, and a projected one puts them back", async () => {
    const map = await render({ vector: PROJECTION, projection: mixed, tiles: withPeriodColumn });
    await setMapPeriod(2030);
    expect(seenMeta).toMatchObject({ projected: true });
    expect(dashed(map)).toBe(true);
    expect(document.body.textContent).toContain("Projected");

    await setMapPeriod(2024);
    expect(seenMeta).toMatchObject({ projected: false });
    expect(dashed(map)).toBe(false);
    expect(map.specs.get("change-line")?.paint).toMatchObject({ "line-color": "#ffffff" });
    expect(document.body.textContent).not.toContain("Projected");
  });
});
