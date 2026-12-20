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
  Popup: class {},
}));
vi.mock("@deck.gl/mapbox", () => ({ MapboxOverlay: class { setProps = vi.fn(); } }));

import { GeoProvider } from "../../src/core/provider";
import { geoComponents } from "../../src/openui";
import { UncertaintyLayerDefinition, uncertaintyLayerProps } from "../../src/openui/UncertaintyLayer";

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

const base = { id: "unc", dataset: "proj_wards_2030" };
const props = UncertaintyLayerDefinition.props;

describe("UncertaintyLayer schema", () => {
  it("accepts a projection ID, with every other prop optional", () => {
    expect(props.safeParse(base).success).toBe(true);
    expect(props.safeParse({ ...base, lowField: "lo", highField: "hi", style: "fade", threshold: 0.1, period: 2030, scenario: "high" }).success).toBe(true);
    expect(props.safeParse({ ...base, lowField: null, highField: null, style: null, threshold: null, period: null, scenario: null }).success).toBe(true);
  });

  it("takes the dataset as a projection ID only (rule 1)", () => {
    expect(uncertaintyLayerProps.safeParse({ ...base, dataset: [36.8, -1.3] }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, dataset: [[[36.8, -1.3], [36.9, -1.3], [36.9, -1.2]]] }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, dataset: { type: "Feature", geometry: {}, properties: {} } }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, dataset: "ds_wards" }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, dataset: "SELECT * FROM proj_wards_2030" }).success).toBe(false);
  });

  it("accepts only hatch or fade as a style, and a positive threshold", () => {
    expect(uncertaintyLayerProps.safeParse({ ...base, style: "dots" }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, threshold: 0 }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, threshold: -0.2 }).success).toBe(false);
  });

  it("refuses a column name that is not a plain identifier, so nothing reaches the SQL", () => {
    expect(uncertaintyLayerProps.safeParse({ ...base, lowField: "low; DROP TABLE x" }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, highField: "1high" }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, lowField: "" }).success).toBe(false);
  });

  it("rejects an unknown key instead of stripping it, and a period that is not a whole number", () => {
    expect(uncertaintyLayerProps.safeParse({ ...base, lat: -1.3 }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, period: 2030.5 }).success).toBe(false);
    expect(uncertaintyLayerProps.safeParse({ ...base, opacity: 2 }).success).toBe(false);
  });

  it("rejects a number array in the dataset slot when the layer is written in OpenUI Lang", () => {
    expect(errorsFor(`u = UncertaintyLayer("unc", [36.8, -1.3], null, null, "hatch", null, null, null)\nroot = GeoMap([0, 0], 2, "light", [u])`)).not.toEqual([]);
  });

  it("accepts a valid layer inside GeoMap, with skipped optional slots as null", () => {
    expect(
      errorsFor(`u = UncertaintyLayer("unc", "proj_wards_2030", null, null, "hatch", 0.1, 2030, null)\nroot = GeoMap([36.8, -1.3], 10, "light", [u])`),
    ).toEqual([]);
  });

  it("is registered as a layer and in the contract", () => {
    expect(geoComponents).toContain(UncertaintyLayerDefinition);
    const json = JSON.stringify(library.toJSONSchema());
    expect(json).toContain("UncertaintyLayer");
    expect(json).not.toContain("GeoChildPlaceholder");
  });
});
