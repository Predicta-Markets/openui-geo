import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { RASTER_COLORMAPS } from "../../src/core/raster-colormaps";
import { INVALID_EXPRESSIONS, VALID_EXPRESSIONS } from "../../src/core/raster-expression.cases";
import { rasterLayerProps } from "../../src/openui/RasterLayer.schema";

const base = {
  id: "rain",
  dataset: "ds_rainfall",
  colormap: "blues",
  range: [0, 100],
  units: "mm",
};

const parse = (overrides: Record<string, unknown> = {}) => rasterLayerProps.safeParse({ ...base, ...overrides });

/** The colormap names geo-server's raster.rs allows, read from the server source. */
function serverColormaps(): string[] {
  const source = readFileSync(join(__dirname, "../../../../server/crates/geo-server/src/raster.rs"), "utf8");
  const m = /PUBLIC_COLORMAPS:\s*&\[&str\]\s*=\s*&\[([^\]]*)\]/.exec(source);
  if (!m) throw new Error("PUBLIC_COLORMAPS not found in raster.rs");
  return [...m[1]!.matchAll(/"([^"]+)"/g)].map((x) => x[1]!);
}

describe("RasterLayer schema", () => {
  it("accepts a valid raster layer, with or without a band expression", () => {
    expect(parse().success).toBe(true);
    expect(parse({ bandExpression: "(b2-b1)/(b2+b1)" }).success).toBe(true);
  });

  it("treats a null optional slot as absent, so positional arguments can skip one", () => {
    expect(parse({ bandExpression: null, units: "mm" }).success).toBe(true);
    expect(parse({ bandExpression: null, units: null, opacity: 0.5 }).success).toBe(true);
  });

  it("rejects a colormap that is not allow-listed", () => {
    expect(parse({ colormap: "magma" }).success).toBe(false);
    expect(parse({ colormap: "Blues" }).success).toBe(false);
  });

  it("rejects a URL, coordinates or GeoJSON in dataset", () => {
    expect(parse({ dataset: "https://example.test/rain.tif" }).success).toBe(false);
    expect(parse({ dataset: "[36.8, -1.3]" }).success).toBe(false);
    expect(parse({ dataset: { type: "Point", coordinates: [36.8, -1.3] } }).success).toBe(false);
    expect(parse({ dataset: "s3://bucket/rain.tif" }).success).toBe(false);
  });

  it("rejects a range with min at or above max", () => {
    expect(parse({ range: [5, 5] }).success).toBe(false);
    expect(parse({ range: [10, 0] }).success).toBe(false);
  });

  it("rejects a range that is not finite, or whose plain form is over 32 characters", () => {
    expect(parse({ range: [0, Number.POSITIVE_INFINITY] }).success).toBe(false);
    expect(parse({ range: [Number.NaN, 1] }).success).toBe(false);
    // 1e-300 in plain decimals is about 300 characters.
    expect(parse({ range: [1e-300, 1] }).success).toBe(false);
    expect(parse({ range: [0, 1e30] }).success).toBe(true);
  });

  it("rejects a range that is not two numbers", () => {
    expect(parse({ range: [0] }).success).toBe(false);
    expect(parse({ range: [0, 1, 2] }).success).toBe(false);
  });

  it.each(VALID_EXPRESSIONS)("accepts the band expression %s", (expression) => {
    expect(parse({ bandExpression: expression }).success).toBe(true);
  });

  it.each(INVALID_EXPRESSIONS)("rejects the band expression %j", (expression) => {
    expect(parse({ bandExpression: expression }).success).toBe(false);
  });

  it("names the server's colormap list: the schema allows exactly what raster.rs allows", () => {
    expect([...RASTER_COLORMAPS].sort()).toEqual(serverColormaps().sort());
  });

  it("rejects a layer id that is not a plain id", () => {
    expect(parse({ id: "Rain Layer" }).success).toBe(false);
  });
});
