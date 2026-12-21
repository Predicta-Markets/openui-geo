// @vitest-environment jsdom
// VectorLayer on a keyed table (a spatial-join output, OUG-43): drawn on its boundary's tiles as one
// level, coloured by its rows joined on the boundary code. A recording fake map and a fake geo-server.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    /** Layer specs by id, as GeoMap added them. */
    specs = new Map<string, { id: string; paint?: Record<string, unknown>; minzoom?: number; maxzoom?: number }>();
    /** Source specs by id. */
    sources = new Map<string, unknown>();
    /** Layer ids, bottom to top. */
    layers: string[] = [];
    styleLoad?: () => void;
    loadListeners: (() => void)[] = [];
    zoom = 2;
    constructor() {
      maps.push(this);
    }
    addControl() {}
    remove() {}
    jumpTo() {}
    once(ev: string, fn: () => void) {
      if (ev === "style.load") this.styleLoad = fn;
    }
    on(ev: string, layerOrFn: string | (() => void), fn?: (e: unknown) => void) {
      if (ev === "style.load") this.loadListeners.push(layerOrFn as () => void);
      void fn;
    }
    off() {}
    loadStyle() {
      this.loadListeners.forEach((fn) => fn());
      this.styleLoad?.();
    }
    getZoom() {
      return this.zoom;
    }
    getStyle() {
      return { layers: [] };
    }
    setStyle() {
      this.layers = [];
      this.sources.clear();
    }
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
    addLayer(spec: { id: string; paint?: Record<string, unknown>; minzoom?: number; maxzoom?: number }) {
      this.specs.set(spec.id, spec);
      this.layers.push(spec.id);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer() {}
    setLayoutProperty() {}
    setPaintProperty() {}
    setLayerZoomRange() {}
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({
  Map: fake.FakeMap,
  Popup: class {
    setLngLat() {
      return this;
    }
    setDOMContent() {
      return this;
    }
    addTo() {
      return this;
    }
    remove() {}
  },
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { GeoProvider } from "./provider";
import { useGeoMapLayers, useLayerMeta, useLayerStatuses, type LayerStatus } from "./layer-registry";
import type { StackItem } from "./layer-stack";
import { VectorLayer, type VectorLayerMeta, type VectorLayerProps } from "./VectorLayer";
import { colorFor } from "./scale";
import type { BoundaryEntry } from "./api-types";

const WARDS = "bnd_ke_adm3_2022";

/** The reference join: per-ward counts of the stage points (testdata). Derived in PostGIS, see the file. */
const REFERENCE = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/stages_wards_join_reference.json"), "utf8")) as {
  per_ward: Record<string, number>;
};

const catalog: BoundaryEntry[] = [
  { id: WARDS, brief: "", min_zoom: 8, max_zoom: 12, code_field: "pcode", name_field: "ward_name", parent: null, vintage: "2022", level_title: "Wards" },
];

const tileJson = (fields: string[]) => ({
  tiles: ["http://tiles.test/{z}/{x}/{y}.pbf"],
  vector_layers: [{ id: "boundary", fields: Object.fromEntries(fields.map((f) => [f, "String"])) }],
});

/** The joined table: the reference counts, without KE047012 (a ward with no row), plus a zero-count ward. */
const JOINED_ROWS = [
  ...Object.entries(REFERENCE.per_ward)
    .filter(([pcode]) => pcode !== "KE047012")
    .map(([pcode, point_count]) => ({ pcode, point_count })),
  { pcode: "KE047013", point_count: 0 },
];

const JOIN_DATASET = {
  id: "ds_join",
  name: "Stages by ward",
  kind: "table",
  geometry_ref: { boundary: WARDS, join_key: "pcode" },
};

interface Server {
  datasets?: Record<string, Record<string, unknown>>;
  rows?: Record<string, unknown>[];
}

/** Every request the fake geo-server saw, as `METHOD url`. */
let requests: string[] = [];
const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function fakeServer(server: Server) {
  return async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? "GET";
    requests.push(`${method} ${url}`);
    if (url.endsWith("/v1/boundaries")) return json({ boundaries: catalog });
    const dataset = url.match(/\/v1\/datasets\/([^/]+)$/);
    if (dataset) {
      const record = server.datasets?.[dataset[1]!];
      return record ? json(record) : json({ error: { code: "not_found", message: "no" } }, 404);
    }
    if (url.endsWith(`/v1/tiles/${WARDS}.json`)) return json(tileJson(["pcode", "ward_name"]));
    if (url.endsWith("/v1/tiles/ds_geo.json")) return json(tileJson(["pcode", "point_count"]));
    if (url.endsWith("/v1/query")) {
      const sql = JSON.parse(String(init?.body)).sql as string;
      if (sql.includes("ds_join")) return json({ rows: server.rows ?? JOINED_ROWS });
      return json({ error: { code: "query_rejected", message: "no" } }, 400);
    }
    return json({ error: { code: "not_found", message: "no" } }, 404);
  };
}

const BASE: VectorLayerProps = {
  id: "joined",
  dataset: "ds_join",
  colorBy: "point_count",
  scale: "sequential",
  breaks: [0, 35, 45, 61],
};

let seenMeta: VectorLayerMeta | undefined;
let statuses: ReadonlyMap<string, LayerStatus> | undefined;
function MetaProbe() {
  seenMeta = useLayerMeta<VectorLayerMeta>("joined");
  return null;
}
let stack: readonly StackItem[] | undefined;
function StatusProbe() {
  statuses = useLayerStatuses();
  stack = useGeoMapLayers();
  return null;
}

function tree(props: Partial<VectorLayerProps>, server: Server, after?: VectorLayerProps) {
  return createElement(
    GeoProvider,
    { endpoint: "http://geo.test", fetch: fakeServer(server) as typeof fetch },
    createElement(
      GeoMap,
      {},
      createElement(VectorLayer, { key: "joined", ...BASE, ...props } as VectorLayerProps),
      after ? createElement(VectorLayer, { key: "after", ...after }) : null,
      createElement(MetaProbe, { key: "meta" }),
      createElement(StatusProbe, { key: "status" }),
    ),
  );
}

let root: Root | undefined;
beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  requests = [];
  seenMeta = undefined;
  statuses = undefined;
  stack = undefined;
  document.body.innerHTML = "";
});

const flush = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));
async function settle() {
  for (let i = 0; i < 12; i++) await flush();
}

async function render(
  props: Partial<VectorLayerProps> = {},
  server: Server = { datasets: { ds_join: JOIN_DATASET } },
  after?: VectorLayerProps,
): Promise<(typeof fake.maps)[number]> {
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(tree(props, server, after));
  });
  await act(async () => fake.maps[fake.maps.length - 1]!.loadStyle());
  await settle();
  return fake.maps[fake.maps.length - 1]!;
}

/** The fill colour expression's pairs: code to colour, and the no-data colour at the end. */
function fillPairs(map: (typeof fake.maps)[number]) {
  const match = map.specs.get("joined-L0-fill")?.paint?.["fill-color"] as unknown[];
  expect(match[0]).toBe("match");
  const pairs = new Map<string, string>();
  for (let i = 2; i < match.length - 1; i += 2) pairs.set(match[i] as string, match[i + 1] as string);
  return { pairs, noData: match[match.length - 1] as string };
}

describe("VectorLayer on a keyed table (spatial-join output)", () => {
  it("makes no request for the join dataset's own tiles, at any point of the render", async () => {
    await render();
    expect(requests.some((r) => r.includes("/v1/tiles/ds_join"))).toBe(false);
    const tileRequests = requests.filter((r) => r.includes("/v1/tiles/"));
    expect(tileRequests).toEqual([`GET http://geo.test/v1/tiles/${WARDS}.json`]);
  });

  it("uses the boundary's tiles as its source", async () => {
    const map = await render();
    const source = JSON.stringify(map.sources.get("joined-L0"));
    expect(source).toContain("tiles.test");
    expect(map.layers).toEqual(expect.arrayContaining(["joined-L0-fill", "joined-L0-line", "joined-L0-highlight"]));
    expect(statuses?.get("joined")?.status).toBe("ready");
  });

  it("colours each ward by its count, through the same scale the legend shows", async () => {
    const map = await render();
    const scale = seenMeta!.scale;
    expect(scale.kind).toBe("sequential");
    const { pairs } = fillPairs(map);
    for (const [pcode, count] of Object.entries(REFERENCE.per_ward)) {
      if (pcode === "KE047012") continue;
      expect(pairs.get(pcode), pcode).toBe(colorFor(scale, count));
    }
  });

  it("keeps its place under a layer declared after it once the dataset resolves", async () => {
    const map = await render({}, { datasets: { ds_join: JOIN_DATASET, ds_geo: { id: "ds_geo", name: "Geo", kind: "geometry" } } }, {
      id: "points",
      dataset: "ds_geo",
      colorBy: "point_count",
      scale: "sequential",
      breaks: [0, 35, 45, 61],
    });
    expect(map.layers).toEqual(expect.arrayContaining(["joined-L0-fill", "points-fill"]));
    // Bottom to top: the join layer stays under the layer declared after it.
    expect(stack?.map((s) => s.id)).toEqual(["joined", "points"]);
  });

  it("gives a ward whose count is zero the class of zero, not the no-data colour", async () => {
    const map = await render();
    const { pairs, noData } = fillPairs(map);
    expect(pairs.get("KE047013")).toBe(colorFor(seenMeta!.scale, 0));
    expect(pairs.get("KE047013")).not.toBe(noData);
  });

  it("gives a ward with no row the no-data colour", async () => {
    const map = await render();
    const { pairs, noData } = fillPairs(map);
    expect(pairs.has("KE047012")).toBe(false);
    expect(noData).toBe(seenMeta!.scale.noData);
  });

  it("keeps the layer title for the legend: no level title and no roll-up", async () => {
    await render();
    expect(seenMeta?.levelTitle).toBeUndefined();
    expect(seenMeta?.rolledUp).toBeUndefined();
    expect(seenMeta?.kind).toBe("vector");
  });

  it("draws at the boundary's own zoom window, with no cross-fade", async () => {
    const map = await render();
    const fill = map.specs.get("joined-L0-fill")!;
    expect(fill.minzoom).toBe(8);
    expect(fill.maxzoom).toBeUndefined();
    expect(fill.paint?.["fill-opacity"]).toBe(0.8);
  });

  it("a keyed table without a boundary still reports an error and draws nothing", async () => {
    const map = await render({}, { datasets: { ds_join: { ...JOIN_DATASET, geometry_ref: { join_key: "pcode" } } } });
    expect(statuses?.get("joined")?.status).toBe("error");
    expect(map.layers.some((l) => l.startsWith("joined"))).toBe(false);
    expect(requests.some((r) => r.includes("/v1/tiles/ds_join"))).toBe(true);
  });

  it.each(["geometry", "tiles", "vector"])("a %s dataset is drawn from its own tiles, as before", async (kind) => {
    const map = await render(
      { dataset: "ds_geo" },
      { datasets: { ds_geo: { id: "ds_geo", name: "Geo", kind } } },
    );
    expect(requests).toContain("GET http://geo.test/v1/tiles/ds_geo.json");
    expect(requests.some((r) => r.includes("/v1/query"))).toBe(false);
    expect(map.layers).toContain("joined-fill");
    expect(statuses?.get("joined")?.status).toBe("ready");
  });

  it("the dataset's own tiles are never requested for a keyed table, even after settling", async () => {
    await render();
    await settle();
    expect(requests.some((r) => r.includes("/v1/tiles/ds_join"))).toBe(false);
  });
});
