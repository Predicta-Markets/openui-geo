import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import { missingColumn, tileLayerInfo, toSource, type TileJson } from "./tilejson";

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
