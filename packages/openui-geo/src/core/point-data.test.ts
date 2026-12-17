import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Binary, Dictionary, Int32, Table, Utf8, Vector, vectorFromArray } from "apache-arrow";
import { describe, expect, it } from "vitest";
import { decodePoints, type PointData } from "./arrow";
import { buildPointAttributes, DEFAULT_POINT_RADIUS, MISSING_COLOUR, radiusScale } from "./point-data";
import { GeoError } from "./errors";

function fixture(name: string): ArrayBuffer {
  const b = readFileSync(join(__dirname, "..", "..", "..", "..", "testdata", name));
  return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength);
}

/** Point data from the fixture, with registrations and stage IDs. */
async function stages(): Promise<PointData> {
  return decodePoints(fixture("stages_sample.arrow"), { numericColumns: ["registrations"] });
}

describe("buildPointAttributes", () => {
  it("returns typed arrays of the right length", async () => {
    const pd = await stages();
    const a = buildPointAttributes(pd, { radiusBy: "registrations", radiusRange: [4, 16], colorBy: "registrations" });
    expect(a.length).toBe(500);
    expect(a.positions).toBeInstanceOf(Float32Array);
    expect(a.positions.length).toBe(1000);
    expect(a.radii).toBeInstanceOf(Float32Array);
    expect(a.radii.length).toBe(500);
    expect(a.colors).toBeInstanceOf(Uint8Array);
    expect(a.colors.length).toBe(2000);
    expect(a.radiusDomain![0]).toBeGreaterThanOrEqual(5);
    expect(a.radiusDomain![1]).toBeLessThanOrEqual(400);
  });

  it("scales radius linearly into the range and uses the default without radiusBy", async () => {
    const pd = await stages();
    const a = buildPointAttributes(pd, { radiusBy: "registrations", radiusRange: [4, 16] });
    const [lo, hi] = a.radiusDomain!;
    const scale = radiusScale([lo, hi], [4, 16]);
    expect(a.radii[0]).toBeCloseTo(scale(pd.numeric.registrations![0]!), 4);
    const flat = buildPointAttributes(pd, {});
    expect(flat.radii.every((r) => r === DEFAULT_POINT_RADIUS)).toBe(true);
  });

  it("draws a null radiusBy at the smallest radius and a neutral colour", () => {
    const pd = fakePd({ value: [1, Number.NaN, 3] });
    const a = buildPointAttributes(pd, { radiusBy: "value", radiusRange: [5, 10], colorBy: "value" });
    expect(a.radii[1]).toBe(5);
    expect(Array.from(a.colors.slice(4, 8))).toEqual(MISSING_COLOUR);
    expect(a.colors[3]).toBe(140);
  });

  it("uses a categorical palette for string colorBy and grey for null", () => {
    const pd = fakeStringPd(["north", "south", null, "north"]);
    const a = buildPointAttributes(pd, { colorBy: "area" });
    expect(Array.from(a.colors.slice(0, 4))).toEqual(Array.from(a.colors.slice(12, 16)));
    expect(a.colors[0]).not.toBe(a.colors[4]);
    expect(Array.from(a.colors.slice(8, 12))).toEqual(MISSING_COLOUR);
  });

  it("maps a dictionary-encoded colorBy through its dictionary indices", () => {
    const dict = vectorFromArray(["a", "b", "a", null], new Dictionary(new Utf8(), new Int32()));
    const pd = fakeVectorPd(dict, 4);
    const a = buildPointAttributes(pd, { colorBy: "area" });
    expect(Array.from(a.colors.slice(0, 4))).toEqual(Array.from(a.colors.slice(8, 12)));
    expect(Array.from(a.colors.slice(12, 16))).toEqual(MISSING_COLOUR);
  });

  it("rejects radiusBy that is not a number column", async () => {
    const pd = await stages();
    expect(() => buildPointAttributes(pd, { radiusBy: "stage_id" })).toThrow(GeoError);
  });

  it("maps a flat domain to the middle radius", () => {
    expect(radiusScale([5, 5], [4, 16])(5)).toBe(10);
  });
});

/** Fake point data with a numeric column, for cases the fixture does not cover. */
function fakePd(numeric: Record<string, number[]>): PointData {
  const n = Object.values(numeric)[0]!.length;
  const table = new Table({
    ...Object.fromEntries(Object.keys(numeric).map((k) => [k, vectorFromArray(numeric[k]!.map((v) => (Number.isNaN(v) ? null : v)), new Int32())])),
  });
  const out: Record<string, Float64Array> = {};
  for (const k of Object.keys(numeric)) out[k] = Float64Array.from(numeric[k]!);
  return {
    length: n,
    positions: new Float64Array(2 * n),
    numeric: out,
    rowIndex: Uint32Array.from({ length: n }, (_, i) => i),
    table,
  };
}

function fakeStringPd(values: (string | null)[]): PointData {
  return fakeVectorPd(vectorFromArray(values, new Utf8()), values.length);
}

function fakeVectorPd(col: Vector, n: number): PointData {
  const table = new Table({ area: col, geometry: vectorFromArray(Array.from({ length: n }, () => new Uint8Array([1])), new Binary()) });
  return {
    length: n,
    positions: new Float64Array(2 * n),
    numeric: {},
    rowIndex: Uint32Array.from({ length: n }, (_, i) => i),
    table,
  };
}
