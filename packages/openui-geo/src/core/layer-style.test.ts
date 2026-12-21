import { validateStyleMin, type StyleSpecification } from "@maplibre/maplibre-gl-style-spec";
import type * as maplibregl from "maplibre-gl";
import { describe, expect, it } from "vitest";
import { BASE_OPACITY, opacityExpression, planLevels, type LevelInfo } from "./levels";
import { DEFAULT_STATE, scaledOpacity, styleLayers } from "./layer-style";

/** MapLibre's own validation errors for a style holding these layers on one vector source. */
function styleErrors(layers: readonly maplibregl.LayerSpecification[]): string[] {
  const sources = Object.fromEntries(layers.map((l) => [(l as { source: string }).source, { type: "vector", tiles: ["http://x/{z}/{x}/{y}"] }]));
  const style = { version: 8, sources, layers } as unknown as StyleSpecification;
  return validateStyleMin(style).map((e) => e.message);
}

describe("levels: an expression opacity and a level's own zoom window survive the shared style (OUG-32)", () => {
  const crossFade = ["interpolate", ["linear"], ["zoom"], 8, 0, 8.5, 0.8];
  const level = {
    id: "pop-L1-fill",
    type: "fill",
    source: "pop-L1",
    minzoom: 8,
    maxzoom: 12,
    paint: { "fill-opacity": crossFade },
  } as unknown as maplibregl.LayerSpecification;

  it("scales each output of the cross-fade by the shared opacity instead of wrapping it", () => {
    const [styled] = styleLayers([level], { visible: true, opacity: 0.5 });
    expect((styled as { paint: Record<string, unknown> }).paint["fill-opacity"]).toEqual([
      "interpolate",
      ["linear"],
      ["zoom"],
      8,
      0,
      8.5,
      0.4,
    ]);
    const [plain] = styleLayers([level], DEFAULT_STATE);
    expect((plain as { paint: Record<string, unknown> }).paint["fill-opacity"]).toBe(crossFade);
  });

  it("MapLibre accepts a scaled cross-fade on fill and line layers, at full and partial shared opacity", () => {
    const counties: LevelInfo = {
      id: "bnd_c",
      minZoom: 0,
      maxZoom: 12,
      codeField: "pcode",
      nameField: null,
      title: "Counties",
      vintage: "2022",
      parent: null,
    };
    const plans = planLevels([counties, { ...counties, id: "bnd_w", title: "Wards", parent: "bnd_c" }, { ...counties, id: "bnd_v", title: "Villages", parent: "bnd_w" }]);
    const layers = plans.flatMap((plan, k) => {
      const common = { source: `s${k}`, "source-layer": "b", minzoom: plan.minzoom, ...(plan.maxzoom !== undefined ? { maxzoom: plan.maxzoom } : {}) };
      const opacity = opacityExpression(plan);
      return [
        { id: `l${k}-fill`, type: "fill", ...common, paint: { "fill-opacity": opacity } },
        { id: `l${k}-line`, type: "line", ...common, paint: { "line-opacity": opacity } },
      ] as unknown as maplibregl.LayerSpecification[];
    });
    for (const opacity of [1, 0.5, 0]) {
      expect(styleErrors(styleLayers(layers, { visible: true, opacity }))).toEqual([]);
    }
  });

  it("scales a step expression's outputs and leaves a number a number", () => {
    expect(scaledOpacity(["step", ["zoom"], 0.8, 6, 0], 0.5)).toEqual(["step", ["zoom"], 0.4, 6, 0]);
    expect(scaledOpacity(BASE_OPACITY, 0.5)).toBeCloseTo(0.4);
  });

  it("keeps the level's own window, and narrows it by a shared window", () => {
    const [styled] = styleLayers([level], DEFAULT_STATE);
    expect(styled).toMatchObject({ minzoom: 8, maxzoom: 12 });
    const [narrowed] = styleLayers([level], { visible: true, opacity: 1, minZoom: 9 });
    expect(narrowed).toMatchObject({ minzoom: 9, maxzoom: 12 });
  });

  it("leaves a layer with no window of its own on the shared window, as before", () => {
    const plain = { id: "x", type: "fill", source: "s", paint: { "fill-opacity": 0.8 } } as unknown as maplibregl.LayerSpecification;
    const [styled] = styleLayers([plain], { visible: true, opacity: 0.5, minZoom: 3 });
    expect(styled).toMatchObject({ minzoom: 3, paint: { "fill-opacity": 0.4 } });
    expect(styled).not.toHaveProperty("maxzoom");
  });
});
