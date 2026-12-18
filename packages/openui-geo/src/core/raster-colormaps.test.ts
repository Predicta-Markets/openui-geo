import { describe, expect, it } from "vitest";
import {
  RASTER_COLORMAPS,
  colormapGradient,
  colormapStops,
  isRasterColormap,
  type RasterColormap,
} from "./raster-colormaps";

describe("raster colormaps", () => {
  it("allow-lists the four server colormaps, in order", () => {
    expect([...RASTER_COLORMAPS]).toEqual(["blues", "viridis", "rdbu", "openui"]);
  });

  it("gives every colormap at least two valid hex stops", () => {
    for (const name of RASTER_COLORMAPS) {
      const stops = colormapStops(name);
      expect(stops.length).toBeGreaterThanOrEqual(2);
      for (const s of stops) expect(s).toMatch(/^#[0-9a-f]{6}$/i);
    }
  });

  it("keeps the server's three openui placeholder stops exactly", () => {
    expect([...colormapStops("openui")]).toEqual(["#eef4fb", "#5c96cc", "#1f4e79"]);
  });

  it("builds a left-to-right CSS gradient from the stops, low end first", () => {
    const gradient = colormapGradient("blues");
    expect(gradient.startsWith("linear-gradient(to right, #f7fbff, ")).toBe(true);
    expect(gradient.endsWith("#08306b)")).toBe(true);
  });

  it("recognises only the allow-listed names", () => {
    expect(isRasterColormap("viridis")).toBe(true);
    expect(isRasterColormap("magma")).toBe(false);
    expect(isRasterColormap("Blues")).toBe(false);
    expect(isRasterColormap("")).toBe(false);
  });

  it("has a stop list for every name, typed by RasterColormap", () => {
    const names: RasterColormap[] = [...RASTER_COLORMAPS];
    for (const n of names) expect(colormapStops(n).length).toBeGreaterThan(0);
  });
});
