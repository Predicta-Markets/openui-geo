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
import { ChangeLayerDefinition, changeLayerProps } from "../../src/openui/ChangeLayer";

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

const base = { id: "change", dataset: "proj_wards_2030", baselinePeriod: 2024, measure: "percent" };
const props = ChangeLayerDefinition.props;

describe("ChangeLayer schema", () => {
  it("accepts a projection ID, a baseline and a measure, with the period and scenario optional", () => {
    expect(props.safeParse(base).success).toBe(true);
    expect(props.safeParse({ ...base, period: 2030, scenario: "high", measure: "absolute" }).success).toBe(true);
    expect(props.safeParse({ ...base, period: null, scenario: null }).success).toBe(true);
  });

  it("takes the dataset as a projection ID only (rule 1)", () => {
    expect(changeLayerProps.safeParse({ ...base, dataset: [36.8, -1.3] }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, dataset: [[[36.8, -1.3], [36.9, -1.3], [36.9, -1.2]]] }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, dataset: { type: "Feature", geometry: {}, properties: {} } }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, dataset: "ds_wards" }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, dataset: "SELECT * FROM proj_wards_2030" }).success).toBe(false);
  });

  it("rejects a period that is not a whole number, and a measure it does not know", () => {
    expect(changeLayerProps.safeParse({ ...base, baselinePeriod: 2024.5 }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, period: 2030.5 }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, measure: "ratio" }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, measure: undefined }).success).toBe(false);
  });

  it("rejects an unknown key instead of stripping it, and a scenario over 64 characters", () => {
    expect(changeLayerProps.safeParse({ ...base, lat: -1.3 }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, scenario: "x".repeat(65) }).success).toBe(false);
    expect(changeLayerProps.safeParse({ ...base, opacity: 2 }).success).toBe(false);
  });

  it("rejects a number array in the dataset slot when the layer is written in OpenUI Lang", () => {
    expect(errorsFor(`c = ChangeLayer("change", [36.8, -1.3], 2024, 2030, null, "percent")\nroot = GeoMap([0, 0], 2, "light", [c])`)).not.toEqual([]);
  });

  it("accepts a valid layer inside GeoMap, with skipped optional slots as null", () => {
    expect(
      errorsFor(`c = ChangeLayer("change", "proj_wards_2030", 2024, 2030, null, "percent")\nroot = GeoMap([36.8, -1.3], 10, "light", [c])`),
    ).toEqual([]);
  });

  it("is registered as a layer and in the contract", () => {
    expect(geoComponents).toContain(ChangeLayerDefinition);
    const json = JSON.stringify(library.toJSONSchema());
    expect(json).toContain("ChangeLayer");
    expect(json).not.toContain("GeoChildPlaceholder");
  });
});
