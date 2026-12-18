import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  Binary,
  Field,
  Int32,
  Int64,
  Schema,
  Table,
  tableToIPC,
  Utf8,
  vectorFromArray,
  type DataType,
} from "apache-arrow";
import { describe, expect, it } from "vitest";
import { decodePoints } from "./arrow";
import { GeoError } from "./errors";

const TESTDATA = join(__dirname, "..", "..", "..", "..", "testdata");
const GEO = new Map([["ARROW:extension:name", "geoarrow.wkb"]]);

function fixture(name: string): ArrayBuffer {
  const b = readFileSync(join(TESTDATA, name));
  return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength);
}

/** One WKB point. `type` is the raw type word; `extra` adds Z or M doubles after x and y. */
function wkb(x: number, y: number, o: { be?: boolean; type?: number; extra?: number; srid?: number } = {}): Uint8Array {
  const { be = false, type = 1, extra = 0, srid } = o;
  const little = !be;
  const size = 5 + (srid === undefined ? 0 : 4) + 16 + 8 * extra;
  const dv = new DataView(new ArrayBuffer(size));
  dv.setUint8(0, be ? 0 : 1);
  dv.setUint32(1, type, little);
  let p = 5;
  if (srid !== undefined) {
    dv.setUint32(p, srid, little);
    p += 4;
  }
  dv.setFloat64(p, x, little);
  dv.setFloat64(p + 8, y, little);
  return new Uint8Array(dv.buffer);
}

/**
 * An Arrow IPC stream from record batches. Each batch is a map of column name to values; the
 * geometry field carries geoarrow.wkb metadata unless `meta` overrides it.
 */
function stream(
  batches: Record<string, unknown[]>[],
  types: Record<string, DataType>,
  meta: Record<string, Map<string, string>> = { geometry: GEO },
): ArrayBuffer {
  const names = Object.keys(types);
  const parts = batches.map(
    (cols) =>
      new Table(Object.fromEntries(names.map((n) => [n, vectorFromArray(cols[n] as never, types[n]!)]))).batches,
  );
  const schema = new Schema(names.map((n) => new Field(n, types[n]!, true, meta[n])));
  const bytes = tableToIPC(new Table(schema, parts.flat()), "stream");
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

const pointTypes = { registrations: new Int32(), geometry: new Binary() };

describe("decodePoints on the recorded fixtures", () => {
  it("reads all 500 points of stages_sample.arrow across its batches", async () => {
    const pd = await decodePoints(fixture("stages_sample.arrow"), { numericColumns: ["registrations"] });
    expect(pd.length).toBe(500);
    expect(pd.positions).toBeInstanceOf(Float64Array);
    expect(pd.positions.length).toBe(1000);
    expect(pd.numeric.registrations).toBeInstanceOf(Float64Array);
    expect(pd.numeric.registrations!.length).toBe(500);
    expect(pd.rowIndex).toBeInstanceOf(Uint32Array);
    expect(Array.from(pd.rowIndex.slice(0, 3))).toEqual([0, 1, 2]);
    // Bounds from the fixture generator: lon 36.65 to 36.95, lat -1.40 to -1.1999.
    for (let k = 0; k < pd.length; k++) {
      const lon = pd.positions[2 * k]!;
      const lat = pd.positions[2 * k + 1]!;
      expect(lon).toBeGreaterThanOrEqual(36.65);
      expect(lon).toBeLessThanOrEqual(36.95);
      expect(lat).toBeGreaterThanOrEqual(-1.4);
      expect(lat).toBeLessThanOrEqual(-1.19);
    }
    for (const v of pd.numeric.registrations!) expect(v >= 5 && v <= 400).toBe(true);
  });

  it("reads the WHERE subset with only rows above 100", async () => {
    const pd = await decodePoints(fixture("stages_sample_where_registrations_gt_100.arrow"), {
      numericColumns: ["registrations"],
    });
    expect(pd.length).toBe(365);
    expect(Array.from(pd.numeric.registrations!).every((v) => v > 100)).toBe(true);
  });

  it("leaves string columns in the table, not in typed arrays", async () => {
    const pd = await decodePoints(fixture("stages_sample.arrow"), { numericColumns: ["registrations"] });
    expect(pd.numeric.stage_id).toBeUndefined();
    expect(pd.table.getChild("stage_id")!.get(0)).toBe("S0001");
  });
});

describe("decodePoints edge cases", () => {
  it("keeps every row aligned across several batches", async () => {
    const batches = [0, 1, 2, 3, 4].map((b) => {
      const rows = Array.from({ length: 100 }, (_, i) => b * 100 + i);
      return {
        registrations: rows,
        geometry: rows.map((r) => wkb(10 + r, -r)),
      };
    });
    const pd = await decodePoints(stream(batches, pointTypes), { numericColumns: ["registrations"] });
    expect(pd.length).toBe(500);
    for (let k = 0; k < pd.length; k++) {
      const row = pd.rowIndex[k]!;
      expect(row).toBe(k);
      expect(pd.positions[2 * k]).toBe(10 + row);
      expect(pd.positions[2 * k + 1]).toBe(-row);
      expect(pd.numeric.registrations![k]).toBe(row);
    }
  });

  it("reads Int64 values above 2^31 exactly", async () => {
    const big = 2 ** 31 + 5;
    const pd = await decodePoints(
      stream(
        [{ n: [BigInt(big), 7n], geometry: [wkb(1, 2), wkb(3, 4)] }],
        { n: new Int64(), geometry: new Binary() },
      ),
      { numericColumns: ["n"] },
    );
    expect(Array.from(pd.numeric.n!)).toEqual([big, 7]);
  });

  it("turns a null numeric into NaN", async () => {
    const pd = await decodePoints(
      stream([{ registrations: [4, null, 9], geometry: [wkb(1, 1), wkb(2, 2), wkb(3, 3)] }], pointTypes),
      { numericColumns: ["registrations"] },
    );
    expect(pd.numeric.registrations![0]).toBe(4);
    expect(Number.isNaN(pd.numeric.registrations![1])).toBe(true);
    expect(pd.numeric.registrations![2]).toBe(9);
  });

  it("drops a null geometry in the middle and keeps the next point's value", async () => {
    const pd = await decodePoints(
      stream([{ registrations: [10, 20, 30], geometry: [wkb(1, 1), null, wkb(3, 3)] }], pointTypes),
      { numericColumns: ["registrations"] },
    );
    expect(pd.length).toBe(2);
    expect(Array.from(pd.rowIndex)).toEqual([0, 2]);
    expect(Array.from(pd.positions)).toEqual([1, 1, 3, 3]);
    expect(Array.from(pd.numeric.registrations!)).toEqual([10, 30]);
    expect(pd.table.getChild("registrations")!.get(pd.rowIndex[1]!)).toBe(30);
  });

  it("drops an empty point (NaN coordinates)", async () => {
    const pd = await decodePoints(
      stream([{ registrations: [1, 2], geometry: [wkb(NaN, NaN), wkb(5, 6)] }], pointTypes),
    );
    expect(pd.length).toBe(1);
    expect(Array.from(pd.positions)).toEqual([5, 6]);
  });

  it("reads big-endian, Z, M, ZM and EWKB points to the right x and y", async () => {
    const geometry = [
      wkb(1, 2, { be: true }), // big-endian point
      wkb(3, 4, { type: 1001, extra: 1 }), // ISO PointZ
      wkb(5, 6, { type: 2001, extra: 1 }), // ISO PointM
      wkb(7, 8, { type: 3001, extra: 2 }), // ISO PointZM
      wkb(9, 10, { type: 0x80000001, extra: 1 }), // EWKB PointZ
      wkb(11, 12, { type: 0x20000001, srid: 4326 }), // EWKB with SRID
    ];
    const pd = await decodePoints(
      stream([{ registrations: [1, 2, 3, 4, 5, 6], geometry }], pointTypes),
    );
    expect(Array.from(pd.positions)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
  });

  it("rejects polygon and line WKB with a clear message", async () => {
    const polygon = new Uint8Array([1, 3, 0, 0, 0]); // type 3, length too short for a point
    const err = await decodePoints(stream([{ registrations: [1], geometry: [polygon] }], pointTypes)).catch((e) => e);
    expect(err).toBeInstanceOf(GeoError);
    expect(err.message).toContain("PointLayer needs point geometry");

    const line = wkb(0, 0);
    line[1] = 2; // LineString type word
    const err2 = await decodePoints(stream([{ registrations: [1], geometry: [line] }], pointTypes)).catch((e) => e);
    expect(err2.code).toBe("invalid_response");
  });

  it("fails without a geoarrow.wkb column unless one is named", async () => {
    const buf = stream([{ registrations: [1], geometry: [wkb(1, 1)] }], pointTypes, {});
    await expect(decodePoints(buf)).rejects.toThrow(/geoarrow.wkb/);
    const pd = await decodePoints(buf, { geometryColumn: "geometry" });
    expect(pd.length).toBe(1);
  });

  it("refuses a Decimal numeric column instead of drawing wrong values", async () => {
    const { Decimal } = await import("apache-arrow");
    const buf = stream(
      // Decimal(precision 10, scale 2) stores 128-bit words: 1.50 is 150.
      [{ amount: [new Uint32Array([150, 0, 0, 0])], geometry: [wkb(1, 1)] }],
      { amount: new Decimal(10, 2), geometry: new Binary() },
    );
    await expect(decodePoints(buf, { numericColumns: ["amount"] })).rejects.toThrow(/Decimal/);
  });

  it("keeps a string column in the table when it is listed as numeric", async () => {
    const pd = await decodePoints(
      stream([{ label: ["a"], geometry: [wkb(1, 1)] }], { label: new Utf8(), geometry: new Binary() }),
      { numericColumns: ["label"] },
    );
    expect(pd.numeric.label).toBeUndefined();
    expect(pd.table.getChild("label")!.get(0)).toBe("a");
  });
});
