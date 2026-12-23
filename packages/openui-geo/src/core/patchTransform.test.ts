import type { Map as MapLibreMap } from "maplibre-gl";
import { describe, expect, it } from "vitest";
import { patchTransform } from "./GeoMap";

const mapWith = (extra: Record<string, unknown>) =>
  ({ getCanvas: () => ({ clientHeight: 420 }), ...extra }) as unknown as MapLibreMap;

describe("patchTransform", () => {
  it("adds the transform fields deck.gl reads when maplibre-gl has none (maplibre-gl 6)", () => {
    const map = mapWith({});
    patchTransform(map);
    const t = (map as unknown as { transform: { height: number; elevation: number } }).transform;
    expect(t.height).toBe(420);
    expect(t.elevation).toBe(0);
  });

  it("leaves a map that has its own transform alone (maplibre-gl 5)", () => {
    const own = { height: 300 };
    const map = mapWith({ transform: own });
    patchTransform(map);
    expect((map as unknown as { transform: unknown }).transform).toBe(own);
  });
});
