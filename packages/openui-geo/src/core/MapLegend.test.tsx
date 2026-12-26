// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { beforeAll, describe, expect, it } from "vitest";
import { LayerRegistry, GeoMapContext } from "./layer-registry";
import { ATTRIBUTION_HEIGHT, LEGEND_BOTTOM, MapLegend } from "./MapLegend";
import { categoricalScale, numericScale } from "./scale";
import type { RasterLayerMeta } from "./RasterLayer";
import type { VectorLayerMeta } from "./VectorLayer";
import type { UncertaintyMeta } from "./uncertainty";

beforeAll(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
});

/** Renders a legend against a registry that holds the given layer metas (no map needed). */
function show(
  legend: { title?: string; layer: string; units?: string },
  layers: Record<string, unknown>,
): HTMLElement {
  const registry = new LayerRegistry();
  for (const [id, meta] of Object.entries(layers)) {
    registry.register({ id, kind: "maplibre", create: () => null, meta });
  }
  const host = document.createElement("div");
  document.body.append(host);
  act(() => {
    createRoot(host).render(
      createElement(
        GeoMapContext.Provider,
        { value: { registry, map: null } },
        createElement(MapLegend, { title: "Change", ...legend }),
      ),
    );
  });
  return host;
}

const diverging: VectorLayerMeta = {
  kind: "vector",
  colorBy: "change_pct",
  scale: numericScale("diverging", { breaks: [-20, -5, 0, 15, 30] }),
  projected: false,
};

describe("MapLegend", () => {
  it("labels a diverging scale with signs and a real minus, units on the first and last label", () => {
    const h = show({ layer: "change", units: "%" }, { change: diverging });
    const labels = [...h.querySelectorAll("span")].map((s) => s.textContent);
    expect(labels).toEqual(expect.arrayContaining(["−20%", "−5", "0", "+15", "+30%"]));
  });

  it("grows with its labels instead of letting the last one run out of the card", () => {
    // A fixed 212 px card clipped "6,000/km²" on the right. The card now has a minimum width and sizes to its labels.
    const h = show({ layer: "change", units: "/km²" }, { change: diverging });
    const card = h.querySelector('[role="region"]') as HTMLElement;
    expect(card.style.minWidth).toBe("212px");
    expect(card.style.width).toBe("max-content");
    expect(card.style.maxWidth).toBe("calc(100% - 32px)");
  });

  it("shows units only when they are set", () => {
    const without = show({ layer: "change" }, { change: diverging });
    expect(without.textContent).not.toContain("%");
    const withUnits = show({ layer: "change", units: "%" }, { change: diverging });
    expect(withUnits.textContent).toContain("%");
  });

  it("shows the Projected key only when the layer's data is projected", () => {
    const observed = show({ layer: "change" }, { change: diverging });
    expect(observed.textContent).not.toContain("Projected values");
    const projected = show({ layer: "change" }, { change: { ...diverging, projected: true } });
    expect(projected.textContent).toContain("Projected values");
    const dashed = [...projected.querySelectorAll<HTMLElement>("span")].find((s) => s.style.borderStyle === "dashed");
    expect(dashed).toBeDefined();
  });

  it("puts the Projected tag beside the title only when the values are projected", () => {
    const observed = show({ title: "Change", layer: "change" }, { change: diverging });
    expect(observed.querySelector('[aria-label="Projected values"]')).toBeNull();
    const projected = show({ title: "Change", layer: "change" }, { change: { ...diverging, projected: true } });
    const tag = projected.querySelector('[aria-label="Projected values"]');
    expect(tag?.textContent).toBe("Projected");
    expect(tag?.parentElement?.textContent).toContain("Change");
  });

  it("titles a levels layer with the level on show, and tags a roll-up as Rolled up", () => {
    const wards = show({ title: "Population", layer: "pop" }, { pop: { ...diverging, levelTitle: "Wards", rolledUp: false } });
    expect(wards.querySelector('[aria-label="Population"]')?.textContent).toContain("Wards");
    expect(wards.textContent).not.toContain("Rolled up");
    const counties = show({ title: "Population", layer: "pop" }, { pop: { ...diverging, levelTitle: "Counties", rolledUp: true } });
    expect(counties.textContent).toContain("Counties");
    expect(counties.textContent).toContain("Rolled up");
  });

  it("shows the No data row only when the layer reports one", () => {
    expect(show({ layer: "change" }, { change: diverging }).textContent).not.toContain("No data");
    expect(show({ layer: "change" }, { change: { ...diverging, hasNoData: true } }).textContent).toContain("No data");
  });

  it("names the category labels for a categorical scale", () => {
    const meta: VectorLayerMeta = {
      kind: "vector",
      colorBy: "landuse",
      scale: categoricalScale(["Farmland", "Water"]),
      projected: false,
    };
    const h = show({ layer: "landuse" }, { landuse: meta });
    expect(h.textContent).toContain("Farmland");
    expect(h.textContent).toContain("Water");
  });

  it("says so when the layer is not on the stack", () => {
    const h = show({ layer: "nope" }, { change: diverging });
    expect(h.textContent).toContain('No layer called "nope".');
  });

  it("draws nothing while the layer is on the stack but its meta has not arrived", () => {
    const h = show({ layer: "change" }, { change: undefined });
    expect(h.querySelector('[role="region"]')).toBeNull();
  });

  it("clears the attribution button in the bottom-right corner", () => {
    expect(LEGEND_BOTTOM).toBeGreaterThanOrEqual(ATTRIBUTION_HEIGHT + 8);
  });

  it("renders the card with the title as its accessible name", () => {
    const h = show({ layer: "change" }, { change: diverging });
    expect(h.querySelector('[role="region"]')?.getAttribute("aria-label")).toBe("Change");
  });
});

const rain: RasterLayerMeta = { kind: "raster", colormap: "blues", range: [0, 100], units: "mm" };

/** The labels under the raster's gradient bar (the title row is a span too, so it is skipped). */
const rampLabels = (h: HTMLElement) => {
  const bar = h.querySelector('[aria-hidden="true"][style*="linear-gradient"]');
  return [...(bar?.nextElementSibling?.querySelectorAll("span") ?? [])].map((s) => s.textContent);
};

describe("MapLegend for a RasterLayer", () => {
  it("shows the range's minimum, midpoint and maximum, with the layer's units on the ends", () => {
    const h = show({ layer: "rain" }, { rain });
    const labels = rampLabels(h);
    expect(labels).toEqual(["0 mm", "50", "100 mm"]);
  });

  it("draws a gradient bar in the colormap's colours, not a class ramp", () => {
    const h = show({ layer: "rain" }, { rain });
    const bar = h.querySelector<HTMLElement>('[aria-hidden="true"][style*="linear-gradient"]');
    expect(bar).not.toBeNull();
    expect(bar!.style.background).toMatch(/#08306b|rgb\(8, 48, 107\)/);
    expect(bar!.style.background).toMatch(/#f7fbff|rgb\(247, 251, 255\)/);
  });

  it("lets the legend's units override the layer's", () => {
    const h = show({ layer: "rain", units: "%" }, { rain });
    const labels = rampLabels(h);
    expect(labels).toEqual(["0%", "50", "100%"]);
  });

  it("shows no units when neither the layer nor the legend sets them", () => {
    const h = show({ layer: "rain" }, { rain: { ...rain, units: undefined } });
    expect(h.textContent).not.toContain("mm");
  });

  it("does not show vector-only rows (Projected, No data) for a raster", () => {
    const h = show({ layer: "rain" }, { rain: { ...rain, colormap: "viridis" } });
    expect(h.textContent).not.toContain("Projected values");
    expect(h.textContent).not.toContain("No data");
  });
});

/**
 * Renders a legend for the "change" layer against a registry the test keeps, so it can hide a layer
 * (LayerControl's override), change a layer's status or re-register one, and see the card follow.
 */
function renderWith(registry: LayerRegistry): HTMLElement {
  const host = document.createElement("div");
  document.body.append(host);
  act(() => {
    createRoot(host).render(
      createElement(
        GeoMapContext.Provider,
        { value: { registry, map: null } },
        createElement(MapLegend, { title: "Change", layer: "change", units: "%" }),
      ),
    );
  });
  return host;
}

describe("MapLegend wide-range key", () => {
  const WIDE = "Wide scenario range";
  const hatch: UncertaintyMeta = { kind: "uncertainty", style: "hatch" };

  function registryWith(uncertainty: unknown): LayerRegistry {
    const registry = new LayerRegistry();
    registry.register({ id: "change", kind: "maplibre", create: () => null, meta: diverging });
    registry.register({ id: "uncertainty", kind: "maplibre", create: () => null, meta: uncertainty });
    return registry;
  }

  it("shows the key with a visible uncertainty layer that has ranges", () => {
    expect(renderWith(registryWith(hatch)).textContent).toContain(WIDE);
  });

  it("shows the key for the fade style too", () => {
    expect(renderWith(registryWith({ kind: "uncertainty", style: "fade" })).textContent).toContain(WIDE);
  });

  it("shows no key without an uncertainty layer", () => {
    const registry = new LayerRegistry();
    registry.register({ id: "change", kind: "maplibre", create: () => null, meta: diverging });
    expect(renderWith(registry).textContent).not.toContain(WIDE);
  });

  it("shows no key when the uncertainty layer is empty (no meta)", () => {
    expect(renderWith(registryWith(undefined)).textContent).not.toContain(WIDE);
  });

  it("drops the key when LayerControl hides the layer, and brings it back when shown again", () => {
    const registry = registryWith(hatch);
    const host = renderWith(registry);
    expect(host.textContent).toContain(WIDE);
    act(() => registry.setOverride("uncertainty", { visible: false }));
    expect(host.textContent).not.toContain(WIDE);
    act(() => registry.setOverride("uncertainty", { visible: true }));
    expect(host.textContent).toContain(WIDE);
  });

  it("drops the key when the uncertainty layer is in error", () => {
    const registry = registryWith(hatch);
    const host = renderWith(registry);
    act(() => registry.setStatus("uncertainty", { status: "error", component: "UncertaintyLayer", error: { code: "x", message: "y" } }));
    expect(host.textContent).not.toContain(WIDE);
  });
});
