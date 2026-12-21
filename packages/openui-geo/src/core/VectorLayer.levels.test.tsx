// @vitest-environment jsdom
// GeoMap with VectorLayer and a stateful fake MapLibre map: it records which sources and layers
// GeoMap adds, removes and moves, so the apply rules can be checked directly.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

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
    on(ev: string, layerOrFn: string | (() => void), fn?: (e: unknown) => void) {
      if (ev === "style.load") this.loadListeners.push(layerOrFn as () => void);
      if (ev === "zoomend") this.zoomListeners.push(layerOrFn as () => void);
      if (typeof layerOrFn === "string" && fn) this.handlers.set(`${ev}|${layerOrFn}`, fn);
    }
    off() {}
    /** Listeners for `zoomend`, called by `setZoom`. */
    zoomListeners: (() => void)[] = [];
    /** Layer event handlers (`mousemove` on a layer id), so a test can fire them. */
    handlers = new Map<string, (e: unknown) => void>();
    /** Moves the map to `z` and fires `zoomend`, as MapLibre does after an animation. */
    setZoom(z: number) {
      this.zoom = z;
      this.zoomListeners.forEach((fn) => fn());
    }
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

/** A popup that keeps the last DOM content it was given, so a test can read the tooltip. */
const popup = vi.hoisted(() => ({ last: undefined as HTMLElement | undefined }));
vi.mock("maplibre-gl", () => ({
  Map: fake.FakeMap,
  Popup: class {
    setLngLat() {
      return this;
    }
    setDOMContent(el: HTMLElement) {
      popup.last = el;
      return this;
    }
    addTo() {
      return this;
    }
    remove() {}
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));


/** The fake map the layer draws on, as the GeoMap tests type it. */
type FakeMapLike = (typeof fake.maps)[number];

let root: Root | undefined;
beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  fake.basemap.labels = [];
  requests = [];
  rollups = 0;
  seenMeta = undefined;
  statuses = undefined;
  popup.last = undefined;
  document.body.innerHTML = "";
});

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import { useLayerMeta, useLayerStatuses, type LayerStatus } from "./layer-registry";
import { VectorLayer, type VectorLayerMeta, type VectorLayerProps } from "./VectorLayer";
import type { BoundaryEntry } from "./api-types";

const COUNTIES = "bnd_ke_adm2_2022";
const WARDS = "bnd_ke_adm3_2022";

const catalog = (countiesNameField: string | null = "county_name", wardsVintage = "2022"): BoundaryEntry[] => [
  { id: COUNTIES, brief: "", min_zoom: 0, max_zoom: 12, code_field: "pcode", name_field: countiesNameField, parent: null, vintage: "2022", level_title: "Counties" },
  { id: WARDS, brief: "", min_zoom: 8, max_zoom: 12, code_field: "pcode", name_field: "ward_name", parent: COUNTIES, vintage: wardsVintage, level_title: "Wards" },
];

/** The fine side's rows: twelve wards, `pop` 1000 plus 100 per ward number (see the values fixture). */
const WARD_ROWS = Array.from({ length: 12 }, (_, i) => ({ pcode: `KE047${String(i + 1).padStart(3, "0")}`, pop: 1000 + 100 * (i + 1) }));

const tileJson = (field: string) => ({
  tiles: ["http://tiles.test/{z}/{x}/{y}.pbf"],
  vector_layers: [{ id: "boundary", fields: { pcode: "String", [field]: "String" } }],
});

interface Server {
  catalog?: BoundaryEntry[];
  dataset?: Record<string, unknown>;
}

/** Every request the fake geo-server saw, as `METHOD url`. */
let requests: string[] = [];
let rollups = 0;

function fakeServer(server: Server) {
  return async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? "GET";
    requests.push(`${method} ${url}`);
    if (url.endsWith("/v1/boundaries") && method === "GET") return json({ boundaries: server.catalog ?? catalog() });
    if (url.endsWith("/v1/datasets/ds_pop")) {
      return json(server.dataset ?? { id: "ds_pop", name: "Population", kind: "table", geometry_ref: { boundary: WARDS, join_key: "pcode" } });
    }
    if (url.endsWith(`/v1/tiles/${COUNTIES}.json`)) return json(tileJson("county_name"));
    if (url.endsWith(`/v1/tiles/${WARDS}.json`)) return json(tileJson("ward_name"));
    if (url.endsWith(`/v1/boundaries/${COUNTIES}/rollup`) && method === "POST") {
      rollups++;
      return json({ dataset_id: "ds_rolled", row_count: 2, expires_at: "2030-01-01T00:00:00Z", label: "Rolled up", method: "parent_sum", from: WARDS, to: COUNTIES }, 201);
    }
    if (url.endsWith("/v1/query")) {
      const sql = JSON.parse(String(init?.body)).sql as string;
      if (sql.includes("ds_rolled")) return json({ rows: [{ pcode: "KE047A", pop: 9300 }, { pcode: "KE047B", pop: 10500 }] });
      if (sql.includes("ds_pop")) return json({ rows: WARD_ROWS });
      return json({ error: { code: "query_rejected", message: "no" } }, 400);
    }
    return json({ error: { code: "not_found", message: "no" } }, 404);
  };
}

const BASE: VectorLayerProps = {
  id: "pop",
  dataset: "ds_pop",
  colorBy: "pop",
  scale: "sequential",
  breaks: [0, 5000, 10000, 12000],
  levels: [COUNTIES, WARDS],
};

let seenMeta: VectorLayerMeta | undefined;
let statuses: ReadonlyMap<string, LayerStatus> | undefined;
function MetaProbe() {
  seenMeta = useLayerMeta<VectorLayerMeta>("pop");
  return null;
}
function StatusProbe() {
  statuses = useLayerStatuses();
  return null;
}

function tree(props: Partial<VectorLayerProps>, server: Server) {
  return createElement(
    GeoProvider,
    { endpoint: "http://geo.test", fetch: fakeServer(server) as typeof fetch },
    createElement(
      GeoMap,
      {},
      createElement(VectorLayer, { key: "pop", ...BASE, ...props } as VectorLayerProps),
      createElement(MetaProbe, { key: "meta" }),
      createElement(StatusProbe, { key: "status" }),
    ),
  );
}

const flush = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));
/** Lets the chained loads (catalog, dataset, roll-up, rows, tiles) finish. */
async function settle() {
  for (let i = 0; i < 12; i++) await flush();
}

async function render(props: Partial<VectorLayerProps> = {}, server: Server = {}): Promise<FakeMapLike> {
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(tree(props, server));
  });
  await act(async () => fake.maps[fake.maps.length - 1]!.loadStyle());
  await settle();
  return fake.maps[fake.maps.length - 1]!;
}

async function rerender(props: Partial<VectorLayerProps> = {}, server: Server = {}): Promise<void> {
  await act(async () => {
    root!.render(tree(props, server));
  });
  await settle();
}

/** The status of the levels layer on the map, if it has one. */
const statusOf = () => statuses?.get("pop");

/** The tooltip text last shown, or undefined when no popup opened. */
const tooltipText = () => popup.last?.textContent ?? undefined;

/** Fires the mouse-move handler of a level's fill, as MapLibre does over an area. */
function hover(map: FakeMapLike, level: number, properties: Record<string, unknown>) {
  const fn = map.handlers.get(`mousemove|pop-L${level}-fill`);
  expect(fn, `a mousemove handler on pop-L${level}-fill`).toBeDefined();
  act(() => fn!({ features: [{ properties }], lngLat: { lng: 36.8, lat: -1.3 } }));
}

describe("VectorLayer with levels: zoom switches the level", () => {
  it("adds one boundary source and three layers per level, and the coarse level is a roll-up", async () => {
    const map = await render();
    expect(map.layers).toEqual(expect.arrayContaining(["pop-L0-fill", "pop-L0-line", "pop-L0-highlight", "pop-L1-fill", "pop-L1-line", "pop-L1-highlight"]));
    expect(map.sources.has("pop-L0")).toBe(true);
    expect(map.sources.has("pop-L1")).toBe(true);
    // The windows: counties to 8.5 (the cross-fade), wards from 8 with no max, so they overzoom past 12.
    expect(map.specs.get("pop-L0-fill")).toMatchObject({ minzoom: 0, maxzoom: 8.5 });
    expect(map.specs.get("pop-L1-fill")).toMatchObject({ minzoom: 8 });
    expect(map.specs.get("pop-L1-fill")).not.toHaveProperty("maxzoom");
    expect(map.specs.get("pop-L1-line")).not.toHaveProperty("maxzoom");
    expect(rollups).toBe(1);
  });

  it("draws every level from its boundary tiles, and never requests the dataset's own tiles", async () => {
    await render();
    expect(requests.filter((r) => r.includes("/v1/tiles/ds_"))).toEqual([]);
    expect(requests).toContain(`GET http://geo.test/v1/tiles/${COUNTIES}.json`);
    expect(requests).toContain(`GET http://geo.test/v1/tiles/${WARDS}.json`);
  });

  it("switches the legend title to the level on show as the zoom changes", async () => {
    const map = await render();
    expect(seenMeta).toMatchObject({ levelTitle: "Counties", rolledUp: true });

    act(() => map.setZoom(9));
    await settle();
    expect(seenMeta).toMatchObject({ levelTitle: "Wards", rolledUp: false });

    act(() => map.setZoom(8));
    await settle();
    expect(seenMeta?.levelTitle).toBe("Counties");
  });

  it("fades the two levels over the band, as the expressions say", async () => {
    const map = await render();
    // The counties fade out from 8 to 8.5 and the wards fade in from 8 to 8.5.
    expect(JSON.stringify(map.specs.get("pop-L0-fill")?.paint?.["fill-opacity"])).toContain("8.5");
    expect(JSON.stringify(map.specs.get("pop-L1-fill")?.paint?.["fill-opacity"])).toContain("8.5");
  });

  it("makes no request on zoom: several zoom changes are one roll-up and no further reads of the tiles", async () => {
    const map = await render();
    const before = requests.length;
    for (const z of [2, 9, 4, 10, 8.25]) {
      act(() => map.setZoom(z));
      await settle();
    }
    expect(rollups).toBe(1);
    expect(requests.filter((r) => r.includes("/v1/tiles/ds_"))).toEqual([]);
    expect(requests.length).toBe(before);
  });

  it("re-rendering with the same props makes no new roll-up and no new read", async () => {
    await render();
    const before = requests.length;
    await rerender();
    expect(rollups).toBe(1);
    expect(requests.length).toBe(before);
  });
});

describe("VectorLayer with levels: tooltips", () => {
  it("shows the name of the level on show, from its name field", async () => {
    const map = await render();
    hover(map, 0, { pcode: "KE047A", county_name: "Sample county A" });
    expect(tooltipText()).toContain("Sample county A");
    expect(tooltipText()).toMatch(/9,?300/);

    act(() => map.setZoom(9));
    await settle();
    popup.last = undefined;
    hover(map, 1, { pcode: "KE047001", ward_name: "Sample ward 1" });
    expect(tooltipText()).toContain("Sample ward 1");
    expect(tooltipText()).toMatch(/1,?100/);
  });

  it("ignores the hover of a level that is faded out, so one area gets one tooltip", async () => {
    const map = await render();
    act(() => map.setZoom(9));
    await settle();
    popup.last = undefined;
    hover(map, 0, { pcode: "KE047A", county_name: "Sample county A" });
    expect(tooltipText()).toBeUndefined();
  });

  it("shows the level title, never a code, when the catalog has no name field", async () => {
    const map = await render({}, { catalog: catalog(null) });
    hover(map, 0, { pcode: "KE047A" });
    expect(tooltipText()).toContain("Counties");
    expect(tooltipText()).not.toContain("KE047A");
  });
});

describe("VectorLayer with levels: refused layers", () => {
  it("a dataset keyed to a level other than the finest is invalid_props", async () => {
    await render({}, { dataset: { id: "ds_pop", name: "Population", kind: "table", geometry_ref: { boundary: COUNTIES, join_key: "pcode" } } });
    expect(statusOf()).toMatchObject({ status: "error", error: { code: "invalid_props" } });
    expect(fake.maps[fake.maps.length - 1]!.layers.some((l) => l.startsWith("pop-L"))).toBe(false);
  });

  it("a level of another vintage is invalid_props", async () => {
    await render({}, { catalog: catalog("county_name", "2019") });
    expect(statusOf()).toMatchObject({ status: "error", error: { code: "invalid_props" } });
  });

  it("an extraFilter with levels is invalid_props", async () => {
    await render({ extraFilter: { expression: ["==", 1, 1], columns: [] } as unknown as VectorLayerProps["extraFilter"] });
    expect(statusOf()).toMatchObject({ status: "error", error: { code: "invalid_props" } });
  });

  it("a projection dataset with levels is invalid_props, and reads no roll-up", async () => {
    await render({}, { dataset: { id: "ds_pop", name: "Population", kind: "projection", geometry_ref: { boundary: WARDS, join_key: "pcode" } } });
    expect(statusOf()).toMatchObject({ status: "error", error: { code: "invalid_props" } });
    expect(rollups).toBe(0);
  });
});
