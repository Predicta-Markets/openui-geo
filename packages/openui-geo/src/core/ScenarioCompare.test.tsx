// @vitest-environment jsdom
// ScenarioCompare, ScenarioControl and the scenario path through VectorLayer, with a fake MapLibre
// and a mocked geo-server. No network, no model: every request is recorded and checked.
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => {
  const maps: FakeMap[] = [];
  class FakeMap {
    center: { lng: number; lat: number };
    zoom: number;
    /** Layer ids drawn, bottom to top, and the spec each was added with. */
    layers: string[] = [];
    specs = new Map<string, { id: string; filter?: unknown[] }>();
    sources = new Map<string, unknown>();
    jumps: { center: [number, number]; zoom: number }[] = [];
    private moveListeners: (() => void)[] = [];
    /** The options the map was created with, and whether rotation was turned off on each handler. */
    opts: Record<string, unknown>;
    rotationOff = { touch: false, keyboard: false };
    touchZoomRotate = { disableRotation: () => (this.rotationOff.touch = true) };
    keyboard = { disableRotation: () => (this.rotationOff.keyboard = true) };
    constructor(opts: { center: [number, number]; zoom: number }) {
      this.opts = opts;
      this.center = { lng: opts.center[0], lat: opts.center[1] };
      this.zoom = opts.zoom;
      maps.push(this);
    }
    addControl() {}
    remove() {}
    once() {}
    on(ev: string, fn: () => void) {
      if (ev === "move") this.moveListeners.push(fn);
    }
    off() {}
    getCenter() {
      return this.center;
    }
    getZoom() {
      return this.zoom;
    }
    getStyle() {
      return { layers: [] };
    }
    jumpTo(opts: { center: [number, number]; zoom: number }) {
      this.jumps.push({ center: opts.center, zoom: opts.zoom });
      this.center = { lng: opts.center[0], lat: opts.center[1] };
      this.zoom = opts.zoom;
      this.moveListeners.forEach((fn) => fn());
    }
    /** A user drag: the camera moves and `move` fires. */
    userMove(center: [number, number], zoom: number) {
      this.center = { lng: center[0], lat: center[1] };
      this.zoom = zoom;
      this.moveListeners.forEach((fn) => fn());
    }
    setStyle() {}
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
    addLayer(spec: { id: string; filter?: unknown[] }) {
      this.layers.push(spec.id);
      this.specs.set(spec.id, spec);
    }
    removeLayer(id: string) {
      this.layers = this.layers.filter((l) => l !== id);
      this.specs.delete(id);
    }
    moveLayer() {}
    setFilter() {}
    setLayoutProperty() {}
    setPaintProperty() {}
    setLayerZoomRange() {}
  }
  return { maps, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: fake.FakeMap, Popup: class {} }));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoMap } from "./GeoMap";
import { ScenarioCompare, type ScenarioCompareProps } from "./ScenarioCompare";
import { ScenarioControl } from "./ScenarioControl";
import { GeoProvider } from "./provider";
import { VectorLayer } from "./VectorLayer";

const ENDPOINT = "https://geo.test";
const PROJECTION_FIELDS = { pcode: "string", change_pct: "number", scenario: "string", period: "number" };
const WARDS_FIELDS = { pcode: "string", change_pct: "number" };

/** Each dataset's kind and the columns its tiles carry. */
const DATASETS: Record<string, { kind: string; fields: Record<string, string> }> = {
  proj_population: { kind: "projection", fields: PROJECTION_FIELDS },
  proj_other: { kind: "projection", fields: PROJECTION_FIELDS },
  ds_wards: { kind: "vector", fields: WARDS_FIELDS },
};

interface Recorded {
  method: string;
  url: string;
}
let requests: Recorded[] = [];

/** A geo-server stand-in: dataset records and inline TileJSON. Nothing reaches the network. */
const fetchImpl = async (input: RequestInfo | URL, init?: RequestInit) => {
  const url = String(input);
  requests.push({ method: init?.method ?? "GET", url });
  const dataset = url.match(/\/v1\/datasets\/([^/?]+)$/);
  if (dataset) {
    const id = decodeURIComponent(dataset[1]!);
    return json({ id, name: `Dataset ${id}`, kind: DATASETS[id]?.kind ?? "vector" });
  }
  const tiles = url.match(/\/v1\/tiles\/([^/]+)\.json$/);
  if (tiles) {
    const id = decodeURIComponent(tiles[1]!);
    const fields = DATASETS[id]?.fields ?? WARDS_FIELDS;
    return json({
      tiles: [`${ENDPOINT}/v1/tiles/${id}/{z}/{x}/{y}.pbf`],
      minzoom: 0,
      maxzoom: 10,
      vector_layers: [{ id: "areas", fields }],
    });
  }
  return json({ error: "not_found" }, 404);
};

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});
let root: Root | undefined;
afterEach(() => {
  if (root) act(() => root!.unmount());
  root = undefined;
  fake.maps.length = 0;
  requests = [];
  document.body.innerHTML = "";
});

/** Lets the dataset and TileJSON requests resolve and the layers draw. */
async function settle() {
  for (let i = 0; i < 6; i++) {
    await act(async () => {
      await new Promise((r) => setTimeout(r, 0));
    });
  }
}

async function render(el: React.ReactElement) {
  const container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
  await act(async () => {
    root!.render(createElement(GeoProvider, { endpoint: ENDPOINT, fetch: fetchImpl }, el));
  });
  await settle();
  return container;
}

const BASE: Omit<ScenarioCompareProps, "left" | "right"> = {
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};

const compare = (over: Partial<ScenarioCompareProps>) =>
  createElement(ScenarioCompare, { ...BASE, left: { dataset: "proj_population", scenario: "low" }, right: { dataset: "proj_population", scenario: "high" }, ...over } as ScenarioCompareProps);

const filterOf = (map: InstanceType<typeof fake.FakeMap>, id: string) => map.specs.get(id)?.filter;

describe("ScenarioCompare", () => {
  it.each(["swipe", "split"] as const)("draws low on the left and high on the right in %s mode", async (mode) => {
    await render(compare({ mode }));
    expect(fake.maps).toHaveLength(2);
    const [left, right] = fake.maps;
    expect(filterOf(left!, "compare-left-fill")).toEqual(["all", ["==", ["get", "scenario"], "low"]]);
    expect(filterOf(right!, "compare-right-fill")).toEqual(["all", ["==", ["get", "scenario"], "high"]]);
  });

  it("compares a year and a date side by side in one filter each", async () => {
    await render(compare({ mode: "split", left: { dataset: "proj_population", period: "2024" }, right: { dataset: "proj_population", period: "2030-06-01" } }));
    const [left, right] = fake.maps;
    expect(filterOf(left!, "compare-left-fill")).toEqual(["all", ["==", ["get", "period"], 2024]]);
    expect(filterOf(right!, "compare-right-fill")).toEqual(["all", ["==", ["get", "period"], "2030-06-01"]]);
  });

  it("draws two different datasets, each side with its own dataset", async () => {
    await render(compare({ mode: "split", left: { dataset: "proj_population", scenario: "low" }, right: { dataset: "proj_other", scenario: "high" } }));
    const urls = requests.map((r) => r.url);
    expect(urls.some((u) => u.endsWith("/v1/tiles/proj_population.json"))).toBe(true);
    expect(urls.some((u) => u.endsWith("/v1/tiles/proj_other.json"))).toBe(true);
    expect(fake.maps[0]!.sources.has("compare-left")).toBe(true);
    expect(fake.maps[1]!.sources.has("compare-right")).toBe(true);
  });

  it("requests the same dataset's TileJSON once when both sides use it", async () => {
    await render(compare({ mode: "swipe" }));
    expect(requests.filter((r) => r.url.endsWith("/v1/tiles/proj_population.json"))).toHaveLength(1);
  });

  it("keeps the two cameras in sync in split mode, in both directions, without a loop", async () => {
    await render(compare({ mode: "split" }));
    const [left, right] = fake.maps as [InstanceType<typeof fake.FakeMap>, InstanceType<typeof fake.FakeMap>];
    await act(async () => left.userMove([12, 4], 5));
    await settle();
    expect(right.jumps).toEqual([{ center: [12, 4], zoom: 5 }]);
    // The move on the right was the sync itself: nothing goes back to the left.
    expect(left.jumps).toEqual([]);

    await act(async () => right.userMove([-3, 8], 6));
    await settle();
    expect(left.jumps.at(-1)).toEqual({ center: [-3, 8], zoom: 6 });
    expect(right.jumps).toHaveLength(1);
  });

  it.each(["split", "swipe"] as const)("locks rotation and tilt on both maps in %s mode, so the cameras cannot drift", async (mode) => {
    await render(compare({ mode }));
    expect(fake.maps).toHaveLength(2);
    for (const map of fake.maps) {
      expect(map.opts).toMatchObject({ dragRotate: false, pitchWithRotate: false, touchPitch: false, maxPitch: 0 });
      expect(map.rotationOff).toEqual({ touch: true, keyboard: true });
    }
  });

  it("keeps the cameras synced in swipe mode too", async () => {
    await render(compare({ mode: "swipe" }));
    const [left, right] = fake.maps as [InstanceType<typeof fake.FakeMap>, InstanceType<typeof fake.FakeMap>];
    await act(async () => right.userMove([40, -10], 3));
    await settle();
    expect(left.jumps.at(-1)).toEqual({ center: [40, -10], zoom: 3 });
  });

  it("has a keyboard-operable divider with an accessible name", async () => {
    const container = await render(compare({ mode: "swipe" }));
    const slider = container.querySelector<HTMLElement>('[role="slider"]')!;
    expect(slider.getAttribute("aria-label")).toBe("Comparison divider");
    expect(slider.getAttribute("aria-valuenow")).toBe("50");
    const key = (k: string) =>
      act(async () => {
        slider.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true }));
      });
    await key("ArrowRight");
    expect(slider.getAttribute("aria-valuenow")).toBe("52");
    await key("ArrowLeft");
    await key("ArrowLeft");
    expect(slider.getAttribute("aria-valuenow")).toBe("48");
    await key("End");
    expect(slider.getAttribute("aria-valuenow")).toBe("100");
    await key("Home");
    expect(slider.getAttribute("aria-valuenow")).toBe("0");
    // A visible focus ring on the handle while the divider has keyboard focus.
    const handle = slider.querySelector<HTMLElement>('span[aria-hidden="true"]')!;
    expect(handle.style.boxShadow).not.toContain("#3b4fd8");
    await act(async () => slider.focus());
    expect(handle.style.boxShadow).toMatch(/(#3b4fd8|rgb\(59, 79, 216\)) 0px 0px 0px 3px|0 0 0 3px (#3b4fd8|rgb\(59, 79, 216\))|3px (#3b4fd8|rgb\(59, 79, 216\))/);
    await act(async () => slider.blur());
    expect(handle.style.boxShadow).not.toMatch(/(#3b4fd8|rgb\(59, 79, 216\)) 0px 0px 0px 3px|0 0 0 3px (#3b4fd8|rgb\(59, 79, 216\))|3px (#3b4fd8|rgb\(59, 79, 216\))/);
  });

  it("switches between swipe and side by side from the mode toggle", async () => {
    const container = await render(compare({ mode: "swipe" }));
    expect(container.querySelector('[role="slider"]')).not.toBeNull();
    const toggle = container.querySelector<HTMLElement>('[role="group"][aria-label="Compare mode"]')!;
    const sideBySide = [...toggle.querySelectorAll("button")].find((b) => b.textContent === "Side by side")!;
    await act(async () => sideBySide.click());
    await settle();
    expect(container.querySelector('[role="slider"]')).toBeNull();
    expect(container.querySelectorAll('[role="region"]')).toHaveLength(2);
  });

  it("shows the Projected tag for projection data and the default captions", async () => {
    const container = await render(compare({ mode: "split" }));
    expect(container.textContent).toContain("Projected");
    expect(container.textContent).toContain("Low");
    expect(container.textContent).toContain("High");
  });

  it("reports a missing scenario column as an error card, and draws nothing for that side", async () => {
    const container = await render(compare({ mode: "split", left: { dataset: "ds_wards", scenario: "low" }, right: { dataset: "proj_population", scenario: "high" } }));
    expect(filterOf(fake.maps[0]!, "compare-left-fill")).toBeUndefined();
    expect(fake.maps[0]!.specs.has("compare-left-fill")).toBe(false);
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("scenario");
    expect(fake.maps[1]!.specs.has("compare-right-fill")).toBe(true);
  });
});

describe("ScenarioControl", () => {
  it("draws only the default scenario's rows once mounted, and a click switches the drawn filter", async () => {
    await render(
      createElement(
        GeoMap,
        null,
        createElement(ScenarioControl),
        createElement(VectorLayer, { id: "proj", dataset: "proj_population", colorBy: "change_pct", scale: "diverging", breaks: [-5, 0, 10] }),
        createElement(VectorLayer, { id: "wards", dataset: "ds_wards", colorBy: "change_pct", scale: "diverging", breaks: [-5, 0, 10] }),
      ),
    );
    const map = fake.maps[0]!;
    expect(filterOf(map, "proj-fill")).toEqual(["all", ["==", ["get", "scenario"], "baseline"]]);
    expect(filterOf(map, "wards-fill")).toBeUndefined();

    const register = requests.length;
    const high = [...document.querySelectorAll<HTMLButtonElement>('[role="group"][aria-label="Scenario"] button')].find((b) => b.textContent === "High")!;
    await act(async () => high.click());
    await settle();
    expect(filterOf(map, "proj-fill")).toEqual(["all", ["==", ["get", "scenario"], "high"]]);
    expect(filterOf(map, "wards-fill")).toBeUndefined();
    expect(high.getAttribute("aria-pressed")).toBe("true");

    // Switching made no dataset registration, no projection call and no model call.
    const after = requests.slice(register);
    expect(after).toEqual([]);
    // The only non-GET request is the projection's read-only periods query, made at mount.
    expect(requests.every((r) => r.method === "GET" || r.url.endsWith("/v1/query"))).toBe(true);
    expect(requests.some((r) => r.url.includes("/v1/projections") || r.url.includes("llm"))).toBe(false);
  });
});
