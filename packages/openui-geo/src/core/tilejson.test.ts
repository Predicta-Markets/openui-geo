import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import {
  formatRescaleNumber,
  missingColumn,
  rescaleParam,
  tileJsonQuery,
  tileLayerInfo,
  toRasterSource,
  toSource,
  type TileJson,
} from "./tilejson";

const rasterFixture = JSON.parse(
  readFileSync(join(__dirname, "../../../../testdata/tilejson/rainfall.json"), "utf8"),
) as TileJson;

describe("formatRescaleNumber", () => {
  it("writes plain decimals, never exponent form", () => {
    expect(formatRescaleNumber(1e-7)).toBe("0.0000001");
    expect(formatRescaleNumber(1e21)).toBe("1" + "0".repeat(21));
    expect(formatRescaleNumber(1e21).length).toBe(22);
    expect(formatRescaleNumber(-0.5)).toBe("-0.5");
    expect(formatRescaleNumber(1600)).toBe("1600");
    expect(formatRescaleNumber(-1.5e-7)).toBe("-0.00000015");
  });

  it("refuses values that are not finite", () => {
    expect(() => formatRescaleNumber(Number.NaN)).toThrow(GeoError);
    expect(() => formatRescaleNumber(Number.POSITIVE_INFINITY)).toThrow(GeoError);
  });

  it("builds min,max for a range", () => {
    expect(rescaleParam([0, 100])).toBe("0,100");
    expect(rescaleParam([1e-7, 1])).toBe("0.0000001,1");
  });
});

describe("tileJsonQuery", () => {
  it("is empty with no params, and keeps a fixed order", () => {
    expect(tileJsonQuery()).toBe("");
    expect(tileJsonQuery({ expression: "b1 * 0.5", colormap: "blues" })).toBe("colormap=blues&expression=b1+*+0.5");
  });
});

describe("toRasterSource", () => {
  it("builds a raster source from a raster TileJSON with no vector_layers", () => {
    const source = toRasterSource(rasterFixture);
    expect(source.type).toBe("raster");
    expect(source.tileSize).toBe(256);
    expect(source.tiles).toEqual(rasterFixture.tiles);
    expect(source.tiles[0]).toContain("colormap=blues");
    expect(source.bounds).toEqual(rasterFixture.bounds);
    expect(rasterFixture.vector_layers).toBeUndefined();
  });

  it("refuses a TileJSON with no tile URLs", () => {
    expect(() => toRasterSource({ tiles: [] })).toThrow(GeoError);
  });
});

const fixture = JSON.parse(
  readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8"),
) as TileJson;

describe("toSource", () => {
  it("passes the server's tile URLs through unchanged, signed query and all", () => {
    const source = toSource(fixture);
    expect(source.type).toBe("vector");
    expect(source.tiles).toEqual(fixture.tiles);
    expect(source.tiles[0]).toContain("exp=1700000000&host=example.test&sig=test");
    expect(source.bounds).toEqual(fixture.bounds);
    expect(source.minzoom).toBe(8);
    expect(source.maxzoom).toBe(12);
  });

  it("does not add a url, a promoteId or any other key MapLibre would need to fetch", () => {
    expect(Object.keys(toSource(fixture)).sort()).toEqual(["bounds", "maxzoom", "minzoom", "tiles", "type"]);
  });

  it("refuses a TileJSON with no tile URLs", () => {
    expect(() => toSource({ tiles: [] })).toThrow(GeoError);
  });
});

describe("tileLayerInfo and missingColumn", () => {
  it("reads the source layer and its fields", () => {
    const info = tileLayerInfo(fixture);
    expect(info.sourceLayer).toBe("wards");
    expect(info.fields).toEqual(["pcode", "ward_name", "change_pct", "pop"]);
  });

  it("names the missing column and the columns the tiles carry", () => {
    const info = tileLayerInfo(fixture);
    expect(missingColumn(info, ["change_pct", "pcode"])).toBeUndefined();
    expect(missingColumn(info, ["ghost"])).toBe(
      'The tiles have no column "ghost". Columns in the tiles: pcode, ward_name, change_pct, pop.',
    );
  });

  it("fails when the TileJSON names no vector layer", () => {
    expect(() => tileLayerInfo({ tiles: ["x"] })).toThrow(/no vector layer/);
  });
});
