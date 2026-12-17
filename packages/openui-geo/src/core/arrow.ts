import type { Data, Table } from "apache-arrow";
import type { ColumnarResult } from "./api-types";
import { EXTENSION_KEY, GEOARROW_WKB } from "./query-contract";
import { GeoError } from "./errors";

/** Decode an Arrow IPC stream into column arrays. apache-arrow loads only here. */
export async function decodeArrow(buf: ArrayBuffer): Promise<ColumnarResult> {
  try {
    const { tableFromIPC } = await import("apache-arrow");
    const table = tableFromIPC(new Uint8Array(buf));
    const columns: Record<string, ArrayLike<unknown>> = {};
    for (const field of table.schema.fields) {
      const col = table.getChild(field.name);
      if (col) columns[field.name] = col.toArray() as ArrayLike<unknown>;
    }
    return { columns, numRows: table.numRows };
  } catch (e) {
    throw new GeoError("invalid_response", `Could not decode Arrow response: ${(e as Error).message}`);
  }
}

/**
 * Point positions and numeric columns, read straight from the Arrow buffers. No per-row objects.
 * `positions` holds lon, lat pairs (2 × length). Every array is aligned with it: entry `k` is the
 * point drawn at `positions[2k]`, and its source row is `rowIndex[k]` (null geometries are dropped).
 * String and other columns stay in `table` and are read lazily for the picked row only.
 */
export interface PointData {
  length: number;
  positions: Float64Array;
  numeric: Record<string, Float64Array>;
  rowIndex: Uint32Array;
  table: Table;
}

export interface PointDecodeOptions {
  /** Geometry column name. Defaults to the one with field metadata `geoarrow.wkb`. */
  geometryColumn?: string;
  /** Columns to read as numbers (Int and Float types). Other types stay in `table`. */
  numericColumns?: readonly string[];
}

const POINT_NEEDED = "PointLayer needs point geometry";

/** Read the point layer's columns from an Arrow IPC stream. Every record batch is read. */
export async function decodePoints(buf: ArrayBuffer, opts: PointDecodeOptions = {}): Promise<PointData> {
  const arrow = await import("apache-arrow");
  let table: Table;
  try {
    table = arrow.tableFromIPC(new Uint8Array(buf));
  } catch (e) {
    throw new GeoError("invalid_response", `Could not decode Arrow response: ${(e as Error).message}`);
  }

  const geometryName = findGeometry(table, opts.geometryColumn);
  const geom = table.getChild(geometryName)!;
  const geomType = geom.type.typeId;
  if (geomType !== arrow.Type.Binary && geomType !== arrow.Type.LargeBinary) {
    throw new GeoError("invalid_response", `Geometry column "${geometryName}" is not binary WKB`);
  }

  const n = table.numRows;
  const rowIndex = new Uint32Array(n);
  const positions = new Float64Array(2 * n);
  let kept = 0;
  let row = 0;
  for (const data of geom.data) {
    const bytes = data.values as Uint8Array;
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const offsets = data.valueOffsets as unknown as ArrayLike<number | bigint>;
    for (let i = 0; i < data.length; i++, row++) {
      const j = data.offset + i;
      if (!isValid(data, j)) continue;
      const start = Number(offsets[j]);
      const end = Number(offsets[j + 1]);
      const pt = readPoint(bytes, view, start, end);
      if (!pt) continue; // empty point: NaN coordinates
      positions[2 * kept] = pt[0];
      positions[2 * kept + 1] = pt[1];
      rowIndex[kept] = row;
      kept += 1;
    }
  }

  const numeric: Record<string, Float64Array> = {};
  for (const name of new Set(opts.numericColumns ?? [])) {
    const col = table.getChild(name);
    if (!col) throw new GeoError("invalid_response", `Column "${name}" is not in the response`);
    const kind = numericKind(col.type as { typeId: number; precision?: number }, arrow);
    if (kind === "other") continue; // stays in the table for lazy reads
    if (kind === "decimal") {
      throw new GeoError("invalid_response", `Column "${name}" is a Decimal; PointLayer reads Int and Float columns only`);
    }
    const full = fillNumeric(col.data, n);
    const out = new Float64Array(kept);
    for (let k = 0; k < kept; k++) out[k] = full[rowIndex[k]!]!;
    numeric[name] = out;
  }

  return {
    length: kept,
    positions: positions.slice(0, 2 * kept),
    numeric,
    rowIndex: rowIndex.slice(0, kept),
    table,
  };
}

function findGeometry(table: Table, requested: string | undefined): string {
  if (requested) {
    if (!table.getChild(requested)) throw new GeoError("invalid_response", `Column "${requested}" is not in the response`);
    return requested;
  }
  const field = table.schema.fields.find((f) => f.metadata.get(EXTENSION_KEY) === GEOARROW_WKB);
  if (!field) throw new GeoError("invalid_response", "No geoarrow.wkb geometry column in the response");
  return field.name;
}

function isValid(data: Data, j: number): boolean {
  const bitmap = data.nullBitmap;
  if (!bitmap || data.nullCount === 0) return true;
  return ((bitmap[j >> 3] ?? 0) & (1 << (j & 7))) !== 0;
}

/** Read x and y from one WKB point, or null for an empty point. Accepts Z, M and ZM and EWKB flags. */
function readPoint(bytes: Uint8Array, view: DataView, start: number, end: number): [number, number] | null {
  if (end - start < 21) throw new GeoError("invalid_response", POINT_NEEDED);
  const order = bytes[start];
  if (order !== 0 && order !== 1) throw new GeoError("invalid_response", POINT_NEEDED);
  const little = order === 1;
  const type = view.getUint32(start + 1, little);
  const hasSrid = (type & 0x20000000) !== 0;
  // Strip the EWKB flags (Z, M, SRID). ISO codes carry Z and M in the thousands digit.
  const base = (type & 0x1fffffff) % 1000;
  if (base !== 1) throw new GeoError("invalid_response", `${POINT_NEEDED}, got WKB type ${type & 0x1fffffff}`);
  const at = start + 5 + (hasSrid ? 4 : 0);
  if (at + 16 > end) throw new GeoError("invalid_response", POINT_NEEDED);
  const x = view.getFloat64(at, little);
  const y = view.getFloat64(at + 8, little);
  if (Number.isNaN(x) || Number.isNaN(y)) return null;
  return [x, y];
}

type NumericKind = "number" | "decimal" | "other";

/** Int and Float (not Float16) are numbers; Decimal is refused; anything else stays lazy. */
function numericKind(type: { typeId: number; precision?: number }, arrow: typeof import("apache-arrow")): NumericKind {
  if (type.typeId === arrow.Type.Decimal) return "decimal";
  if (type.typeId === arrow.Type.Int) return "number";
  if (type.typeId === arrow.Type.Float) return type.precision === arrow.Precision.HALF ? "other" : "number";
  return "other";
}

/** Every chunk's values as Float64, with null as NaN. Int64 and Uint64 go through Number. */
function fillNumeric(chunks: readonly Data[], n: number): Float64Array {
  const out = new Float64Array(n);
  let row = 0;
  for (const data of chunks) {
    const values = data.values as ArrayLike<number | bigint>;
    for (let i = 0; i < data.length; i++) {
      const j = data.offset + i;
      out[row + i] = isValid(data, j) ? Number(values[j]) : Number.NaN;
    }
    row += data.length;
  }
  return out;
}
