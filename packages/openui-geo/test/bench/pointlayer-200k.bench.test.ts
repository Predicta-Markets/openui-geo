// Headless benchmark of the PointLayer attribute path for 200k points. It measures decode and
// attribute build in Node, not browser frame time (jsdom and Node have no WebGL). The number is
// logged for the PR; the only assertion on time is a very generous budget so a loaded runner does
// not flake.
import { Binary, Field, Float64, Int32, Schema, Table, tableToIPC, vectorFromArray, type DataType } from "apache-arrow";
import { describe, expect, it } from "vitest";
import { decodePoints } from "../../src/core/arrow";
import { buildPointAttributes } from "../../src/core/point-data";

const N = 200_000;
const CHUNK = 4096;
const GEO = new Map([["ARROW:extension:name", "geoarrow.wkb"]]);

/** 200k little-endian WKB points on a grid over Nairobi, with a registrations-like number column. */
function syntheticStream(): ArrayBuffer {
  const types: Record<string, DataType> = { registrations: new Int32(), score: new Float64(), geometry: new Binary() };
  const schema = new Schema([
    new Field("registrations", types.registrations!, true),
    new Field("score", types.score!, true),
    new Field("geometry", types.geometry!, true, GEO),
  ]);
  const batches = [];
  for (let start = 0; start < N; start += CHUNK) {
    const end = Math.min(N, start + CHUNK);
    const rows = Array.from({ length: end - start }, (_, i) => start + i);
    const geometry = rows.map((r) => {
      const dv = new DataView(new ArrayBuffer(21));
      dv.setUint8(0, 1);
      dv.setUint32(1, 1, true);
      dv.setFloat64(5, 36.65 + (r % 1000) * 0.0003, true);
      dv.setFloat64(13, -1.4 + Math.floor(r / 1000) * 0.0003, true);
      return new Uint8Array(dv.buffer);
    });
    const part = new Table({
      registrations: vectorFromArray(rows.map((r) => r % 400), types.registrations!),
      score: vectorFromArray(rows.map((r) => (r % 97) / 97), types.score!),
      geometry: vectorFromArray(geometry, types.geometry!),
    });
    batches.push(...part.batches);
  }
  const bytes = tableToIPC(new Table(schema, batches), "stream");
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

describe("PointLayer 200k attribute benchmark", () => {
  it("decodes and styles 200k points into typed arrays within a generous budget", async () => {
    const buf = syntheticStream();

    const t0 = performance.now();
    const pd = await decodePoints(buf, { numericColumns: ["registrations", "score"] });
    const t1 = performance.now();
    const attrs = buildPointAttributes(pd, { radiusBy: "registrations", radiusRange: [4, 16], colorBy: "score" });
    const t2 = performance.now();

    expect(pd.length).toBe(N);
    expect(pd.positions).toBeInstanceOf(Float64Array);
    expect(pd.positions.length).toBe(2 * N);
    expect(attrs.positions).toBeInstanceOf(Float32Array);
    expect(attrs.radii).toBeInstanceOf(Float32Array);
    expect(attrs.colors).toBeInstanceOf(Uint8Array);
    expect(attrs.colors.length).toBe(4 * N);
    expect(attrs.length).toBe(N);

    console.log(
      `pointlayer-200k: decodePoints ${(t1 - t0).toFixed(1)} ms, buildPointAttributes ${(t2 - t1).toFixed(1)} ms ` +
        `(${N} points, ${Math.ceil(N / CHUNK)} record batches, headless Node)`,
    );
    // Generous: catches an accidental per-row object path, not normal jitter.
    expect(t2 - t0).toBeLessThan(20_000);
  }, 60_000);
});
