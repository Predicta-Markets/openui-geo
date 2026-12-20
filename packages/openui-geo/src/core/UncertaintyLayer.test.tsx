// @vitest-environment jsdom
// UncertaintyLayer against a fake geo-server (the range rows are testdata/projection_wards_2030_range_sample.arrow,
// read from disk; no network, no model) and a fake MapLibre map that records the layers GeoMap adds, the
// images it is given and the events it fires.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Bool, Float64, Table, Utf8, tableFromIPC, tableToIPC, vectorFromArray } from "apache-arrow";
import { act, createElement, useEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    layers: string[] = [];
    specs = new Map<string, { id: string; paint?: Record<string, unknown>; filter?: unknown }>();
    sources = new Map<string, unknown>();
    images = new Map<string, unknown>();
    addImageCalls: string[] = [];
    listeners = new Map<string, ((e: unknown) => void)[]>();
    styleLoad?: () => void;
    constructor() {
      maps.push(this);
    }
    addControl() {}
    remove() {}
    jumpTo() {}
    once(ev: string, fn: () => void) {
      if (ev === "style.load") this.styleLoad = fn;
    }
    on(ev: string, layerOrFn: string | ((e: unknown) => void), fn?: (e: unknown) => void) {
      if (typeof layerOrFn === "function") (this.listeners.get(ev) ?? this.listeners.set(ev, []).get(ev)!).push(layerOrFn);
      else if (fn) (this.listeners.get(`${ev}|${layerOrFn}`) ?? this.listeners.set(`${ev}|${layerOrFn}`, []).get(`${ev}|${layerOrFn}`)!).push(fn);
    }
    off(ev: string, fn: (e: unknown) => void) {
      const list = this.listeners.get(ev);
      if (list) this.listeners.set(ev, list.filter((f) => f !== fn));
    }
    /** Fires an event the way MapLibre does: every listener, in registration order. */
    emit(ev: string, data: unknown) {
      for (const f of this.listeners.get(ev) ?? []) f(data);
    }
    /** A style load: the images are dropped, as MapLibre does on setStyle. Then style.load fires. */
    loadStyle() {
      this.styleLoad?.();
      this.emit("style.load", {});
    }
    hasImage(id: string) {
      return this.images.has(id);
    }
    addImage(id: string, img: unknown) {
      this.addImageCalls.push(id);
      this.images.set(id, img);
    }
    getStyle() {
      return { layers: [] };
    }
    getZoom() {
      return 2;
    }
    setStyle() {
      this.layers = [];
      this.sources.clear();
    }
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
    addLayer(spec: { id: string; paint?: Record<string, unknown>; filter?: unknown }) {
      this.specs.set(spec.id, spec);
      this.layers.push(spec.id);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer() {}
    setPaintProperty() {}
    setLayoutProperty() {}
    setLayerZoomRange() {}
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { LayerControl } from "./LayerControl";
import { MapLegend } from "./MapLegend";
import { UncertaintyLayer, ensureHatchImage, type UncertaintyLayerProps } from "./UncertaintyLayer";
import { GeoProvider } from "./provider";
import { useGeoMapContext, type LayerRegistry } from "./layer-registry";
import { HATCH_IMAGE_ID } from "./uncertainty";
import type { TileJson } from "./tilejson";
import { ARROW_MIME } from "./query-contract";

const tilejson = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8")) as TileJson;
const RANGE_FIXTURE = readFileSync(join(__dirname, "../../../../testdata/projection_wards_2030_range_sample.arrow"));
/** The three wide wards of the range fixture (spread 0.30). The other nine are narrow (0.02). */
const WIDE = ["KE047002", "KE047007", "KE047011"];
const WARDS = Array.from({ length: 12 }, (_, i) => `KE0470${String(i + 1).padStart(2, "0")}`);

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  queries = [];
  registry = undefined;
  document.body.innerHTML = "";
});

let queries: string[] = [];
let registry: LayerRegistry | undefined;

function arrow(columns: Record<string, { type: "utf8" | "f64" | "bool"; values: unknown[] }>): ArrayBuffer {
  const types = { utf8: new Utf8(), f64: new Float64(), bool: new Bool() };
  const table = new Table(
    Object.fromEntries(
      Object.entries(columns).map(([name, c]) => [name, vectorFromArray(c.values as never[], types[c.type] as never)]),
    ),
  );
  const bytes = tableToIPC(table, "stream");
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

/**
 * The range query's answer for the fixture: its rows, with the has_low / has_high flags the SQL adds.
 * The client decodes a null bound to 0, so the flags are what say a bound is set.
 */
function fixtureRanges(): ArrayBuffer {
  const rows = [...tableFromIPC(new Uint8Array(RANGE_FIXTURE))].map((r) => r.toJSON() as Record<string, unknown>);
  return arrow({
    feature_id: { type: "utf8", values: rows.map((r) => r.feature_id as string) },
    value: { type: "f64", values: rows.map((r) => r.value as number) },
    low: { type: "f64", values: rows.map((r) => r.low as number) },
    high: { type: "f64", values: rows.map((r) => r.high as number) },
    has_low: { type: "bool", values: rows.map(() => true) },
    has_high: { type: "bool", values: rows.map(() => true) },
  });
}

/** Ranges with no bound: what an observed period returns. */
function observedRanges(): ArrayBuffer {
  return arrow({
    feature_id: { type: "utf8", values: WARDS },
    value: { type: "f64", values: WARDS.map((_, i) => 100 + i) },
    low: { type: "f64", values: WARDS.map(() => 0) },
    high: { type: "f64", values: WARDS.map(() => 0) },
    has_low: { type: "bool", values: WARDS.map(() => false) },
    has_high: { type: "bool", values: WARDS.map(() => false) },
  });
}

/** Every ward with the same relative width, (105 - 95) / 100 = 0.1, exact in floating point: the degenerate case. */
function equalRanges(): ArrayBuffer {
  return arrow({
    feature_id: { type: "utf8", values: WARDS },
    value: { type: "f64", values: WARDS.map(() => 100) },
    low: { type: "f64", values: WARDS.map(() => 95) },
    high: { type: "f64", values: WARDS.map(() => 105) },
    has_low: { type: "bool", values: WARDS.map(() => true) },
    has_high: { type: "bool", values: WARDS.map(() => true) },
  });
}

/** Period rows for the periods query: observed 2019 to 2024, projected 2025 to 2030. */
const PERIOD_ROWS = [2019, 2020, 2021, 2022, 2023, 2024, 2025, 2026, 2027, 2028, 2029, 2030];

interface Opts {
  ranges?: "fixture" | "equal";
}

/** The fake geo-server: the projection record, its periods, its tiles and the range query. */
function fetchImpl(opts: Opts = {}) {
  return async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.endsWith("/v1/datasets/proj_wards_2030")) {
      return json({ id: "proj_wards_2030", name: "Wards 2030", kind: "projection", geometry_ref: "ds_wards" });
    }
    if (url.endsWith("/v1/tiles/ds_wards.json")) return json(tilejson);
    if (url.endsWith("/v1/query")) {
      const { sql } = JSON.parse(String(init?.body)) as { sql: string };
      queries.push(sql);
      if (sql.includes("SELECT period, is_projected")) {
        return arrowResponse(
          arrow({
            period: { type: "utf8", values: PERIOD_ROWS.map(String) },
            is_projected: { type: "bool", values: PERIOD_ROWS.map((p) => p > 2024) },
          }),
        );
      }
      if (sql.includes("AS low")) {
        if (sql.includes("period = '2030'")) {
          return arrowResponse(opts.ranges === "equal" ? equalRanges() : fixtureRanges());
        }
        return arrowResponse(observedRanges());
      }
      return json({ error: { code: "not_found", message: "no" } }, 404);
    }
    return json({ error: { code: "not_found", message: "no" } }, 404);
  };
}

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const arrowResponse = (body: ArrayBuffer) => new Response(body, { headers: { "content-type": ARROW_MIME } });

/** Captures the registry for assertions. */
function Probe() {
  registry = useGeoMapContext().registry;
  return null;
}

/** Sets the dataset's period whenever `period` changes (what a TimeSlider does). */
function SetPeriod({ period }: { period?: number }) {
  const { registry } = useGeoMapContext();
  useEffect(
    () => registry.setPeriod("proj_wards_2030", period === undefined ? undefined : { field: "period", value: String(period) }),
    [registry, period],
  );
  return null;
}

function tree(props: Partial<UncertaintyLayerProps>, mapPeriod?: number, legend = false) {
  return createElement(
    GeoProvider,
    { endpoint: "http://geo.test", fetch: fetchImpl(currentOpts) as typeof fetch },
    createElement(
      GeoMap,
      { basemap: "light" },
      createElement(UncertaintyLayer, { id: "uncertainty", dataset: "proj_wards_2030", ...props } as UncertaintyLayerProps),
      legend ? createElement(MapLegend, { title: "Wide range", layer: "uncertainty" }) : null,
      createElement(LayerControl),
      createElement(Probe),
      createElement(SetPeriod, { key: "period", period: mapPeriod }),
    ),
  );
}

let currentOpts: Opts = {};

async function mount(props: Partial<UncertaintyLayerProps> = {}, mapPeriod?: number, opts: Opts = {}, legend = false) {
  currentOpts = opts;
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => root!.render(tree(props, mapPeriod, legend)));
  const map = fake.maps[fake.maps.length - 1]!;
  await act(async () => map.loadStyle());
  await flush();
  return { map, host };
}

const flush = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));

/** The hatched ward codes: the filter's literal list. */
function hatchedOf(map: { specs: Map<string, { filter?: unknown }> }): string[] | undefined {
  const filter = map.specs.get("uncertainty-hatch")?.filter as unknown[] | undefined;
  if (!filter) return undefined;
  return [...((filter[2] as unknown[])[1] as string[])].sort();
}

/** The fade opacity (the alpha of the white fill) a `match` expression gives for one key. */
function fadeFor(map: { specs: Map<string, { paint?: Record<string, unknown> }> }, key: string): number | undefined {
  const expr = map.specs.get("uncertainty-fade")?.paint?.["fill-color"] as unknown[] | undefined;
  if (!expr) return undefined;
  for (let i = 2; i < expr.length - 1; i += 2) {
    if (expr[i] === key) return Number(/([\d.]+)\)$/.exec(expr[i + 1] as string)?.[1]);
  }
  return undefined;
}

describe("UncertaintyLayer hatch", () => {
  it("hatches the three wide wards and not the nine narrow ones, on the default threshold", async () => {
    const { map } = await mount({ period: 2030 });
    await vi.waitFor(() => expect(map.layers).toContain("uncertainty-hatch"));
    expect(hatchedOf(map)).toEqual([...WIDE].sort());
    expect(map.specs.get("uncertainty-hatch")!.paint?.["fill-pattern"]).toBe(HATCH_IMAGE_ID);
  });

  it("takes an explicit threshold: 0.1 gives the same wards, 0.9 gives none", async () => {
    const low = await mount({ period: 2030, threshold: 0.1 });
    await vi.waitFor(() => expect(low.map.layers).toContain("uncertainty-hatch"));
    expect(hatchedOf(low.map)).toEqual([...WIDE].sort());
    act(() => root!.unmount());
    root = undefined;
    fake.maps.length = 0;

    const high = await mount({ period: 2030, threshold: 0.9 });
    await vi.waitFor(() => expect(high.map.layers).toContain("uncertainty-hatch"));
    expect(hatchedOf(high.map)).toEqual([]);
  });

  it("hatches nothing and raises no error when every width is equal", async () => {
    const { map } = await mount({ period: 2030 }, undefined, { ranges: "equal" });
    await vi.waitFor(() => expect(map.layers).toContain("uncertainty-hatch"));
    expect(hatchedOf(map)).toEqual([]);
    expect(registry!.statuses().get("uncertainty")?.status).toBe("ready");
  });

  it("draws nothing and raises no error for an observed period without intervals", async () => {
    const { map } = await mount({ period: 2024 });
    await vi.waitFor(() => expect(queries.some((q) => q.includes("period = '2024'"))).toBe(true));
    await flush();
    expect(map.layers).not.toContain("uncertainty-hatch");
    expect(registry!.statuses().get("uncertainty")?.status).toBe("ready");
    expect(registry!.metas().get("uncertainty")).toBeUndefined();
  });

  it("reads the period from the prop first, then the map's period, then the latest period", async () => {
    await mount({ period: 2030 }, 2024);
    await vi.waitFor(() => expect(queries.some((q) => q.includes("period = '2030'"))).toBe(true));
    expect(queries.some((q) => q.includes("period = '2024'"))).toBe(false);
  });

  it("follows the map's period when the prop is not set", async () => {
    await mount({}, 2030);
    await vi.waitFor(() => expect(queries.some((q) => q.includes("period = '2030'"))).toBe(true));
  });

  it("falls back to the latest period with no TimeSlider and no period prop", async () => {
    const { map } = await mount({});
    await vi.waitFor(() => expect(map.layers).toContain("uncertainty-hatch"));
    expect(queries.some((q) => q.includes("period = '2030'"))).toBe(true);
  });

  it("reads the baseline scenario by default", async () => {
    await mount({ period: 2030 });
    await vi.waitFor(() => expect(queries.some((q) => q.includes("scenario = 'baseline'"))).toBe(true));
  });

  it("refuses a lowField that is not a column name, before any range query is made", async () => {
    await mount({ period: 2030, lowField: "low; DROP TABLE x" });
    await vi.waitFor(() => expect(registry!.statuses().get("uncertainty")?.status).toBe("error"));
    expect(registry!.statuses().get("uncertainty")?.error?.code).toBe("query_rejected");
    expect(queries.some((q) => q.includes("DROP"))).toBe(false);
  });
});

describe("UncertaintyLayer fade", () => {
  it("fades each area in proportion to its width: the wide wards most, the narrow ones least", async () => {
    const { map } = await mount({ period: 2030, style: "fade" });
    await vi.waitFor(() => expect(map.layers).toContain("uncertainty-fade"));
    expect(map.layers).not.toContain("uncertainty-hatch");
    expect(fadeFor(map, WIDE[0]!)).toBeCloseTo(0.6, 6);
    expect(fadeFor(map, "KE047001")).toBeCloseTo((0.02 / 0.3) * 0.6, 6);
    expect(map.specs.get("uncertainty-fade")!.paint!["fill-opacity"]).toBe(1);
  });
});

describe("UncertaintyLayer hatch image", () => {
  it("adds the hatch image once, and again when the style reloads or the image goes missing", async () => {
    const { map } = await mount({ period: 2030 });
    await vi.waitFor(() => expect(map.layers).toContain("uncertainty-hatch"));
    expect(map.addImageCalls).toEqual([HATCH_IMAGE_ID]);

    // A missing image is added again; the image is in place, so nothing else is added.
    map.images.delete(HATCH_IMAGE_ID);
    map.emit("styleimagemissing", { id: HATCH_IMAGE_ID });
    expect(map.addImageCalls).toEqual([HATCH_IMAGE_ID, HATCH_IMAGE_ID]);
    map.emit("styleimagemissing", { id: "some-other-image" });
    expect(map.addImageCalls).toHaveLength(2);

    // A style load drops the images (as setStyle does) and the image is added again.
    map.images.clear();
    map.loadStyle();
    expect(map.addImageCalls).toHaveLength(3);
    expect(map.hasImage(HATCH_IMAGE_ID)).toBe(true);
  });

  it("does not add the image again while it is still there", () => {
    const map = new fake.FakeMap();
    ensureHatchImage(map as never);
    ensureHatchImage(map as never);
    expect(map.addImageCalls).toEqual([HATCH_IMAGE_ID]);
  });
});
