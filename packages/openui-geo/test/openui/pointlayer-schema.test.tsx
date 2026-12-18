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
import { PointLayerDefinition } from "../../src/openui/PointLayer";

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

const props = PointLayerDefinition.props;

describe("PointLayer schema", () => {
  it("accepts one dataset or one query", () => {
    expect(props.safeParse({ id: "p", dataset: "ds_stages_sample", radiusBy: "registrations" }).success).toBe(true);
    expect(props.safeParse({ id: "p", query: "SELECT * FROM ds_stages_sample WHERE registrations > 100" }).success).toBe(true);
  });

  it("rejects dataset and query together, and neither", () => {
    expect(props.safeParse({ id: "p", dataset: "ds_a", query: "SELECT 1" }).success).toBe(false);
    expect(props.safeParse({ id: "p" }).success).toBe(false);
    expect(errorsFor(`p = PointLayer("p", "ds_a", "SELECT 1")\nroot = GeoMap([0, 0], 2, "light", [p])`).join(" ")).toContain(
      "exactly one of dataset or query",
    );
  });

  it("rejects number arrays in the dataset and query slots", () => {
    expect(props.safeParse({ id: "p", dataset: [36.8, -1.3] }).success).toBe(false);
    expect(props.safeParse({ id: "p", dataset: null, query: "SELECT 1" }).success).toBe(true);
    expect(props.safeParse({ id: "p", query: [[36.8, -1.3]] }).success).toBe(false);
    expect(errorsFor(`p = PointLayer("p", [[36.8, -1.3]])\nroot = GeoMap([0, 0], 2, "light", [p])`)).not.toEqual([]);
  });

  it("rejects coordinates in a positional slot that takes a dataset", () => {
    expect(errorsFor(`p = PointLayer("p", [[36.8, -1.3]], null)\nroot = GeoMap([0, 0], 2, "light", [p])`)).not.toEqual([]);
  });

  it("rejects an unknown extra prop instead of stripping it", () => {
    expect(props.safeParse({ id: "p", dataset: "ds_a", lat: -1.3 }).success).toBe(false);
  });

  it("rejects an inverted radius range", () => {
    expect(props.safeParse({ id: "p", dataset: "ds_a", radiusRange: [16, 4] }).success).toBe(false);
    expect(props.safeParse({ id: "p", dataset: "ds_a", radiusRange: [4, 16] }).success).toBe(true);
  });

  it("treats a null optional slot as absent, so positional arguments can skip one", () => {
    expect(props.safeParse({ id: "p", dataset: "ds_a", query: null }).success).toBe(true);
    expect(props.safeParse({ id: "p", dataset: null, query: null }).success).toBe(false);
  });

  it("accepts a valid layer inside GeoMap", () => {
    expect(
      errorsFor(`p = PointLayer("p", "ds_stages_sample", null, "registrations", [4, 16], "registrations", ["stage_id"])\nroot = GeoMap([36.8, -1.3], 10, "light", [p])`),
    ).toEqual([]);
  });

  it("keeps coordinates and raw rows out of the contract", () => {
    const json = JSON.stringify(library.toJSONSchema());
    expect(json).not.toContain("GeoChildPlaceholder");
    expect(json).toContain("PointLayer");
  });
});
