// @vitest-environment jsdom
// RasterLayer through the real OpenUI Renderer: positional arguments, where a skipped optional slot
// arrives as null. Null means absent, so a model can give units or shared props without an expression.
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

const library = createLibrary({ components: geoComponents, root: "GeoMap" });

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

/** OpenUI's errors plus the layer's alert text. */
function run(layer: string): { errors: string[] } {
  const seen: OpenUIError[][] = [];
  const fetch = (() => new Promise<Response>(() => {})) as typeof globalThis.fetch;
  const response = `rain = ${layer}\nroot = GeoMap([36.8, -1.3], 6, "light", [rain])`;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() =>
    root.render(
      createElement(
        GeoProvider,
        { endpoint: "http://geo.test", fetch },
        createElement(Renderer, { response, library, onError: (e) => seen.push(e) }),
      ),
    ),
  );
  const alert = host.querySelector('[role="alert"]')?.textContent;
  act(() => root.unmount());
  host.remove();
  return { errors: [...seen.flat().map((e) => e.message), ...(alert ? [alert] : [])] };
}

describe("RasterLayer in OpenUI Lang", () => {
  it("draws with units after a skipped band expression", () => {
    expect(run(`RasterLayer("rain", "ds_rainfall", "blues", [0, 100], null, "mm")`).errors).toEqual([]);
  });

  it("draws with a shared prop after skipped band expression and units", () => {
    expect(run(`RasterLayer("rain", "ds_rainfall", "blues", [0, 100], null, null, 0.5)`).errors).toEqual([]);
  });

  it("draws with no trailing arguments, and with a real expression", () => {
    expect(run(`RasterLayer("rain", "ds_rainfall", "blues", [0, 100])`).errors).toEqual([]);
    expect(run(`RasterLayer("rain", "ds_rainfall", "rdbu", [-1, 1], "(b2-b1)/(b2+b1)", "NDVI")`).errors).toEqual([]);
  });

  it("still rejects coordinates in the dataset slot", () => {
    expect(run(`RasterLayer("rain", [36.8, -1.3], "blues", [0, 100])`).errors).not.toEqual([]);
  });
});
