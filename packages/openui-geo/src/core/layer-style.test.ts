import type * as maplibregl from "maplibre-gl";
import { describe, expect, it } from "vitest";
import { DEFAULT_STATE, styleLayers } from "./layer-style";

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

  it("multiplies an expression by the shared opacity instead of replacing it", () => {
    const [styled] = styleLayers([level], { visible: true, opacity: 0.5 });
    expect((styled as { paint: Record<string, unknown> }).paint["fill-opacity"]).toEqual(["*", crossFade, 0.5]);
    const [plain] = styleLayers([level], DEFAULT_STATE);
    expect((plain as { paint: Record<string, unknown> }).paint["fill-opacity"]).toBe(crossFade);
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
