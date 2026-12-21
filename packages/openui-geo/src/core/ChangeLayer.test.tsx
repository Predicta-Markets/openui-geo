// @vitest-environment jsdom
// ChangeLayer against a fake geo-server (the projection rows are shaped like testdata/projection_sample.parquet,
// mocked in code; no network, no model, no POST /v1/projections) and a fake MapLibre map that records
// what GeoMap adds, restyles and hooks up.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Bool, Float64, Table, Utf8, tableToIPC, vectorFromArray } from "apache-arrow";
import { act, createElement, useEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  const popups: { content?: HTMLElement; removed: boolean }[] = [];
  class FakeMap {
    calls: string[] = [];
    layers: string[] = [];
    specs = new Map<string, { id: string; paint?: Record<string, unknown>; layout?: Record<string, unknown> }>();
    sources = new Map<string, unknown>();
    handlers = new Map<string, (e: unknown) => void>();
    paints: [string, string, unknown][] = [];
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
    on(ev: string, layerOrFn: string | (() => void), fn?: (e: unknown) => void) {
      if (typeof layerOrFn === "string" && fn) this.handlers.set(`${ev}|${layerOrFn}`, fn);
    }
    off(ev: string, layer: string) {
      this.handlers.delete(`${ev}|${layer}`);
    }
    loadStyle() {
      this.styleLoad?.();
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
    zoomIn() {}
    zoomOut() {}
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
      this.sources.delete(id);
    }
    addLayer(spec: { id: string; paint?: Record<string, unknown>; layout?: Record<string, unknown> }) {
      this.calls.push(`addLayer ${spec.id}`);
      this.specs.set(spec.id, spec);
      this.layers.push(spec.id);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
    }
    moveLayer() {}
    setPaintProperty(id: string, name: string, value: unknown) {
      this.paints.push([id, name, value]);
    }
    setLayoutProperty() {}
    setLayerZoomRange() {}
  }
  class FakePopup {
    record = { content: undefined as HTMLElement | undefined, removed: false };
    constructor() {
      popups.push(this.record);
    }
    setLngLat() {
      return this;
    }
    setDOMContent(el: HTMLElement) {
      this.record.content = el;
      return this;
    }
    addTo() {
      return this;
    }
    remove() {
      this.record.removed = true;
    }
  }
  return { maps, popups, FakeMap, FakePopup };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: fake.FakePopup }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { contrastRatio, composite, textColorFor } from "./contrast";
import { GeoError } from "./errors";
import { GeoMap } from "./GeoMap";
import { DIVERGING_NEGATIVE_BY_COUNT, DIVERGING_POSITIVE_BY_COUNT, NO_DATA, TEXT_DARK, TEXT_LIGHT } from "./palette";
import { ChangeLayer, buildChangeBundle, changeOf, changesOf, LABEL_LIMIT, type ChangeLayerProps } from "./ChangeLayer";
import { GeoProvider } from "./provider";
import { isLabelLayer } from "./layer-style";
import { LayerControl } from "./LayerControl";
import { MapLegend } from "./MapLegend";
import { useLayerMeta, useGeoMapContext, type LayerRegistry } from "./layer-registry";
import { formatSigned, type ChangeMeasure } from "./scale";
import type { AreaValues } from "./projection-adapter";
import type { TileJson } from "./tilejson";
import { ARROW_MIME } from "./query-contract";

const tilejson = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8")) as TileJson;

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  fake.popups.length = 0;
  queries = [];
  registry = undefined;
  meta = undefined;
  document.body.innerHTML = "";
});

/**
 * The 12 wards of testdata/projection_sample.parquet, baseline. 2024 is the fixture's value; 2030 is the
 * fixture's, except KE047002, which is given a fall so the scale has a negative side (mocked).
 */
const FIXTURE_2024 = [750, 215.9, 710, 796.8, 711.8, 170.9, 736, 994.6, 907.7, 625.8, 918.2, 297.3];
const FIXTURE_2030 = [949, 273.2, 898.3, 1008.2, 900.6, 216.3, 931.3, 1258.4, 1148.6, 791.8, 1161.8, 376.2];
const WARDS = FIXTURE_2024.map((_, i) => `KE0470${String(i + 1).padStart(2, "0")}`);
const VALUES: Record<number, number[]> = { 2024: FIXTURE_2024, 2030: FIXTURE_2030.map((v, i) => (i === 1 ? 150 : v)) };

/** Period rows for the periods query: observed 2019 to 2024, projected 2025 to 2030. */
const PERIOD_ROWS = [2019, 2020, 2021, 2022, 2023, 2024, 2025, 2026, 2027, 2028, 2029, 2030].map((p) => ({
  period: p,
  is_projected: p > 2024,
}));

let queries: string[] = [];
let registry: LayerRegistry | undefined;
let meta: { projected: boolean; scale: { kind: string; colors: string[] } } | undefined;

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

interface Opts {
  projection?: "fail" | "record-kind-observed";
  /** Message for a rejected query. */
  rejection?: string;
}

/** The fake geo-server. It answers the projection's periods, areas, dataset and tile requests. */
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
      if (opts.projection === "fail") {
        return json({ error: { code: "query_rejected", message: opts.rejection ?? "This projection can't be read yet" } }, 400);
      }
      if (sql.includes("SELECT period, is_projected")) {
        return arrowResponse(
          arrow({
            period: { type: "utf8", values: PERIOD_ROWS.map((r) => String(r.period)) },
            is_projected: { type: "bool", values: PERIOD_ROWS.map((r) => r.is_projected) },
          }),
        );
      }
      // The areas query: the two periods in the IN list, for the scenario named in the WHERE clause.
      const periods = [...new Set([...sql.matchAll(/'(\d{4})'/g)].map((m) => Number(m[1])))];
      const rows: { id: string; period: number; value: number }[] = [];
      for (const p of periods) WARDS.forEach((id, i) => rows.push({ id, period: p, value: VALUES[p]![i]! }));
      return arrowResponse(
        arrow({
          feature_id: { type: "utf8", values: rows.map((r) => r.id) },
          period: { type: "utf8", values: rows.map((r) => String(r.period)) },
          value: { type: "f64", values: rows.map((r) => r.value) },
          is_projected: { type: "bool", values: rows.map((r) => r.period > 2024) },
        }),
      );
    }
    return json({ error: { code: "not_found", message: "no" } }, 404);
  };
}

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const arrowResponse = (body: ArrayBuffer) => new Response(body, { headers: { "content-type": ARROW_MIME } });

/** Captures the registry and the layer's legend meta, for assertions. */
function Probe() {
  registry = useGeoMapContext().registry;
  meta = useLayerMeta<NonNullable<typeof meta>>("change");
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

function tree(props: Partial<ChangeLayerProps>, mapPeriod?: number, legend = true, controls = true) {
  return createElement(
    GeoProvider,
    { endpoint: "http://geo.test", fetch: fetchImpl(currentOpts) as typeof fetch },
    createElement(
      GeoMap,
      { basemap: "light" },
      createElement(ChangeLayer, {
        id: "change",
        dataset: "proj_wards_2030",
        baselinePeriod: 2024,
        measure: "percent",
        ...props,
      } as ChangeLayerProps),
      legend ? createElement(MapLegend, { title: "Change in registrations", layer: "change", units: "%" }) : null,
      controls ? createElement(LayerControl) : null,
      createElement(Probe),
      createElement(SetPeriod, { key: "period", period: mapPeriod }),
    ),
  );
}

let currentOpts: Opts = {};

async function mount(props: Partial<ChangeLayerProps> = {}, mapPeriod?: number, opts: Opts = {}, legend = true, controls = true) {
  currentOpts = opts;
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => root!.render(tree(props, mapPeriod, legend, controls)));
  const map = fake.maps[fake.maps.length - 1]!;
  await act(async () => map.loadStyle());
  await flush();
  return { map, host };
}

const flush = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));
const dashed = (map: { specs: Map<string, { paint?: Record<string, unknown> }> }) =>
  map.specs.get("change-line")?.paint?.["line-dasharray"] !== undefined;

/** Colour a `match` expression gives for one key, from its [key, value, ...] pairs. */
function matchFor(expr: unknown, key: string): unknown {
  const list = expr as unknown[];
  for (let i = 2; i < list.length - 1; i += 2) if (list[i] === key) return list[i + 1];
  return list[list.length - 1];
}

describe("ChangeLayer data", () => {
  it("joins the projection to its boundary and colours each area by its change, centred on 0", async () => {
    const { map } = await mount({ period: 2030, measure: "percent" });
    await vi.waitFor(() => expect(map.layers).toContain("change-fill"));
    const fill = map.specs.get("change-fill")!.paint!["fill-color"];
    // Ward 2 fell (about −30.5%) and so is blue; every other ward rose by 26.53% and is orange.
    expect(DIVERGING_NEGATIVE_BY_COUNT[2]).toContain(matchFor(fill, "KE047002") as string);
    expect(DIVERGING_POSITIVE_BY_COUNT[3]).toContain(matchFor(fill, "KE047001") as string);
    expect(matchFor(fill, "KE047099")).toBe(NO_DATA);
    expect(map.specs.get("change-fill")!.paint!["fill-opacity"]).toBe(0.8);
  });

  it("reads the baseline scenario by default, and the scenario it is given", async () => {
    await mount({ period: 2030 });
    await vi.waitFor(() => expect(queries.some((q) => q.includes("IN ('2024', '2030')"))).toBe(true));
    expect(queries.some((q) => q.includes("scenario = 'baseline'"))).toBe(true);
  });

  it("reads the scenario it is given", async () => {
    await mount({ period: 2030, scenario: "high" });
    await vi.waitFor(() => expect(queries.some((q) => q.includes("scenario = 'high'"))).toBe(true));
  });

  it("gives projected marks for a projected period, and none for an observed one", async () => {
    const shown = await mount({ period: 2030 });
    await vi.waitFor(() => expect(dashed(shown.map)).toBe(true));
    expect(meta).toMatchObject({ projected: true });
    await act(async () => root!.unmount());
    root = undefined;
    document.body.innerHTML = "";

    const observed = await mount({ period: 2024 });
    await vi.waitFor(() => expect(observed.map.layers).toContain("change-line"));
    expect(dashed(observed.map)).toBe(false);
    expect(observed.map.specs.get("change-line")?.paint).toMatchObject({ "line-color": "#ffffff" });
    expect(meta).toMatchObject({ projected: false });
  });

  it("falls back to the latest period when no period is given", async () => {
    const { map } = await mount({});
    await vi.waitFor(() => expect(dashed(map)).toBe(true));
    expect(queries.some((q) => q.includes("IN ('2024', '2030')"))).toBe(true);
  });

  it("uses an explicit period prop before the map's period", async () => {
    const { map } = await mount({ period: 2030 }, 2024);
    await vi.waitFor(() => expect(dashed(map)).toBe(true));
    expect(queries.some((q) => q.includes("IN ('2024', '2030')"))).toBe(true);
  });

  it("uses the map's period when the layer has no period prop", async () => {
    const { map } = await mount({}, 2024);
    await vi.waitFor(() => expect(map.layers).toContain("change-line"));
    await vi.waitFor(() => expect(dashed(map)).toBe(false));
  });

  it("shows a rejected query as an error card with the reason", async () => {
    const { host } = await mount({ period: 2030 }, undefined, { projection: "fail", rejection: "Scenario not found" });
    await vi.waitFor(() => expect(host.textContent).toContain("Scenario not found"));
    expect(registry?.statuses().get("change")?.status).toBe("error");
  });

  it("reports a dataset that is not a projection, without a values query", async () => {
    const f = fetchImpl({});
    const wrong = async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input).endsWith("/v1/datasets/proj_wards_2030")) {
        return json({ id: "proj_wards_2030", name: "Wards", kind: "vector" });
      }
      return f(input, init);
    };
    const host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () =>
      root!.render(
        createElement(GeoProvider, { endpoint: "http://geo.test", fetch: wrong as typeof fetch }, createElement(GeoMap, null, createElement(ChangeLayer, { id: "change", dataset: "proj_wards_2030", baselinePeriod: 2024, measure: "percent", period: 2030 }))),
      ),
    );
    await vi.waitFor(() => expect(host.textContent).toContain("is not a projection"));
    expect(queries).toHaveLength(0);
  });
});

describe("ChangeLayer label contrast", () => {
  it("draws dark labels on a light halo, and keeps the dark label at the LayerControl opacity of 0.5", async () => {
    const { map } = await mount({ period: 2030 });
    await vi.waitFor(() => expect(map.layers).toContain("change-label"));
    const paint = map.specs.get("change-label")!.paint!;
    const color = paint["text-color"];
    expect(matchFor(color, "KE047002")).toBe(TEXT_DARK);
    expect(paint["text-halo-color"]).toBe(TEXT_LIGHT);

    // The fill is 0.8 at full opacity. LayerControl's opacity multiplies it, so at 0.5 it is 0.4.
    await act(async () => registry!.setOverride("change", { opacity: 0.5 }));
    await flush();
    expect(map.paints).toContainEqual(["change-fill", "fill-opacity", 0.4]);
    // The label is not restyled: its colour is still the dark one.
    expect(matchFor(map.specs.get("change-label")!.paint!["text-color"], "KE047001")).toBe(TEXT_DARK);

    // And the dark label reaches 4.5:1 on the composite of every diverging fill at 0.8 and at 0.4.
    for (const fill of [...DIVERGING_NEGATIVE_BY_COUNT[2], ...DIVERGING_POSITIVE_BY_COUNT[4]]) {
      for (const opacity of [0.8, 0.4]) {
        expect(contrastRatio(textColorFor(fill, opacity), composite(fill, opacity))).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("writes a signed label from the name and the value, for a rise and a fall", async () => {
    const { map } = await mount({ period: 2030 });
    await vi.waitFor(() => expect(map.layers).toContain("change-label"));
    const text = map.specs.get("change-label")!.layout!["text-field"];
    const falls = matchFor((text as unknown[])[3], "KE047002");
    expect(falls).toBeDefined();
    // The expression reads the ward name and a signed value per key.
    expect(JSON.stringify(text)).toContain(formatSigned(changeOf({ baseline: 215.9, shown: 150 }, "percent")!, "percent"));
    expect(JSON.stringify(text)).toContain("+26.53%");
  });
});

describe("ChangeLayer integration with GeoMap, LayerControl and MapLegend", () => {
  const mapPeriodPill = (host: HTMLElement) => host.querySelectorAll('[aria-label="Projected values"]');

  it("shows the projected look at 2030, and removes every mark at an observed period", async () => {
    const { map, host } = await mount({ measure: "percent" }, 2030);
    await vi.waitFor(() => expect(dashed(map)).toBe(true));
    // The Projected tag on the map (top centre) and in the legend, and the dashed key.
    expect(mapPeriodPill(host)).toHaveLength(2);
    expect(host.textContent).toContain("Projected values");
    // The map's overlay (the only div at left 50%) holds the tag, at the top centre with no right edge.
    const overlay = [...host.querySelectorAll<HTMLElement>("div")].find((d) => d.style.left === "50%")!;
    expect(overlay.querySelector('[aria-label="Projected values"]')).not.toBeNull();
    expect(overlay.style.top).toBe("16px");
    expect(overlay.style.right).toBe("");
    // LayerControl's panel (top right) does not hold the tag.
    const panel = [...host.querySelectorAll<HTMLElement>("div")].find((d) => d.style.right === "16px" && d.style.top === "16px");
    expect(panel).toBeDefined();
    expect(panel!.contains(overlay)).toBe(false);

    // Hover a projected ward: the tooltip says projected.
    const hover = map.handlers.get("mousemove|change-fill")!;
    hover({ features: [{ properties: { pcode: "KE047001", ward_name: "Sample ward 1" } }], lngLat: {} });
    expect(fake.popups.at(-1)!.content!.getAttribute("aria-label")).toContain("projected");

    await act(async () => root!.render(tree({ measure: "percent" }, 2024)));
    await vi.waitFor(() => expect(dashed(map)).toBe(false));
    expect(mapPeriodPill(host)).toHaveLength(0);
    expect(host.textContent).not.toContain("Projected");
    expect(map.specs.get("change-line")?.paint).toMatchObject({ "line-color": "#ffffff" });
    hover({ features: [{ properties: { pcode: "KE047001", ward_name: "Sample ward 1" } }], lngLat: {} });
    expect(fake.popups.at(-1)!.content!.getAttribute("aria-label")).not.toContain("projected");
  });

  it("removes the legend's Projected key at an observed period", async () => {
    const { host } = await mount({ measure: "percent" }, 2030);
    await vi.waitFor(() => expect(host.textContent).toContain("Projected values"));
    await act(async () => root!.render(tree({ measure: "percent" }, 2024)));
    await flush();
    expect(host.textContent).not.toContain("Projected values");
  });
});

describe("buildChangeBundle", () => {
  const geometry = { dataset: "ds_wards", key: "pcode", label: "ward_name" };
  const areas = new Map<string, AreaValues>([
    ["KE047001", { baseline: 100, shown: 141 }],
    ["KE047002", { baseline: 100, shown: 98 }],
  ]);

  it("builds a fill, a line and labels, and a legend scale with 0 in the middle", () => {
    const b = buildChangeBundle({ id: "change", geometry, tilejson, areas, measure: "percent", projected: true });
    expect(b.layers.map((l) => l.id)).toEqual(["change-fill", "change-line", "change-label"]);
    // Only the labels are marked, so GeoMap keeps them above an overlay such as UncertaintyLayer.
    expect(b.layers.map(isLabelLayer)).toEqual([false, false, true]);
    expect(b.scale.breaks).toContain(0);
    expect(b.units).toBe("%");
    expect(b.changes.get("KE047001")).toBeCloseTo(41, 5);
    expect(b.changes.get("KE047002")).toBeCloseTo(-2, 5);
  });

  it("drops the labels above the limit and keeps the colours", () => {
    const many = new Map<string, AreaValues>();
    for (let i = 0; i <= LABEL_LIMIT; i++) many.set(`K${i}`, { baseline: 1, shown: 2 + (i % 3) });
    const b = buildChangeBundle({ id: "change", geometry, tilejson, areas: many, measure: "absolute", projected: false });
    expect(b.layers.map((l) => l.id)).toEqual(["change-fill", "change-line"]);
  });

  it("throws invalid_props when the tiles lack the join column", () => {
    expect(() =>
      buildChangeBundle({ id: "change", geometry: { ...geometry, key: "ward_code" }, tilejson, areas, measure: "percent", projected: false }),
    ).toThrow(GeoError);
  });

  it("is valid with no values, and when every change is zero", () => {
    const none = buildChangeBundle({ id: "change", geometry, tilejson, areas: new Map(), measure: "percent", projected: false });
    expect(none.layers.map((l) => l.id)).toEqual(["change-fill", "change-line"]);
    const zero = buildChangeBundle({
      id: "change",
      geometry,
      tilejson,
      areas: new Map([["KE047001", { baseline: 5, shown: 5 }]]),
      measure: "absolute",
      projected: false,
    });
    expect(zero.scale.breaks).toContain(0);
  });

  it("gives no change for a percentage with a zero baseline, and reads absolute changes", () => {
    expect(changeOf({ baseline: 0, shown: 4 }, "percent")).toBeUndefined();
    expect(changeOf({ baseline: 0, shown: 4 }, "absolute")).toBe(4);
    expect(changeOf({ shown: 4 }, "absolute")).toBeUndefined();
    const m: ChangeMeasure = "absolute";
    expect(changesOf(new Map([["a", { baseline: 1, shown: 3 }]]), m).get("a")).toBe(2);
  });
});
