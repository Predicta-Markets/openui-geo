// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { createLibrary, Renderer, type OpenUIError } from "@openuidev/react-lang";
import { beforeAll, describe, expect, it, vi } from "vitest";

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
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoProvider } from "../../src/core/provider";
import { geoComponents } from "../../src/openui";
import { HexLayerDefinition } from "../../src/openui/HexLayer";

const library = createLibrary({ components: geoComponents, root: "GeoMap" });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

/** Everything the user would see go wrong: OpenUI's own errors plus the layer's alert text. */
function errorsFor(response: string): string[] {
  const seen: OpenUIError[][] = [];
  const host = document.createElement("div");
  document.body.append(host);
  act(() =>
    createRoot(host).render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch: (() => new Promise<Response>(() => {})) as typeof fetch },
        createElement(Renderer, { response, library, onError: (e) => seen.push(e) }),
      ),
    ),
  );
  const alert = host.querySelector('[role="alert"]')?.textContent;
  host.remove();
  return [...seen.flat().map((e) => e.message), ...(alert ? [alert] : [])];
}

const props = HexLayerDefinition.props;

describe("HexLayer schema", () => {
  it("accepts one dataset or one query, with defaults for the rest", () => {
    expect(props.safeParse({ id: "h", dataset: "ds_stages_sample" }).success).toBe(true);
    expect(props.safeParse({ id: "h", dataset: "ds_stages_sample", resolution: 8, metric: "registrations", aggregation: "sum" }).success).toBe(true);
    expect(props.safeParse({ id: "h", query: "SELECT * FROM ds_stages_sample WHERE registrations > 100" }).success).toBe(true);
  });

  it("rejects dataset and query together, and neither", () => {
    expect(props.safeParse({ id: "h", dataset: "ds_a", query: "SELECT 1" }).success).toBe(false);
    expect(props.safeParse({ id: "h" }).success).toBe(false);
    expect(errorsFor(`h = HexLayer("h", "ds_a", "SELECT 1")\nroot = GeoMap([0, 0], 2, "light", [h])`).join(" ")).toContain(
      "exactly one of dataset or query",
    );
  });

  it("accepts resolutions 4 to 10 and rejects 3 and 11", () => {
    for (const resolution of [4, 8, 10]) expect(props.safeParse({ id: "h", dataset: "ds_a", resolution }).success).toBe(true);
    for (const resolution of [3, 11, 8.5]) expect(props.safeParse({ id: "h", dataset: "ds_a", resolution }).success).toBe(false);
    expect(errorsFor(`h = HexLayer("h", "ds_a", null, 11)\nroot = GeoMap([0, 0], 2, "light", [h])`).join(" ")).toContain("resolution");
  });

  it("accepts only the four aggregations", () => {
    for (const aggregation of ["count", "sum", "mean", "max"]) {
      expect(props.safeParse({ id: "h", dataset: "ds_a", aggregation, metric: "registrations" }).success).toBe(true);
    }
    expect(props.safeParse({ id: "h", dataset: "ds_a", aggregation: "median" }).success).toBe(false);
  });

  it("needs a metric column for sum, mean and max", () => {
    expect(props.safeParse({ id: "h", dataset: "ds_a", aggregation: "sum" }).success).toBe(false);
    expect(props.safeParse({ id: "h", dataset: "ds_a", aggregation: "mean", metric: "count" }).success).toBe(false);
    expect(props.safeParse({ id: "h", dataset: "ds_a", aggregation: "count" }).success).toBe(true);
  });

  it("rejects number arrays and coordinates in the dataset and query slots", () => {
    expect(props.safeParse({ id: "h", dataset: [36.8, -1.3] }).success).toBe(false);
    expect(props.safeParse({ id: "h", query: [[36.8, -1.3]] }).success).toBe(false);
    expect(props.safeParse({ id: "h", dataset: null, query: "SELECT 1" }).success).toBe(true);
    expect(errorsFor(`h = HexLayer("h", [[36.8, -1.3]])\nroot = GeoMap([0, 0], 2, "light", [h])`)).not.toEqual([]);
  });
});
