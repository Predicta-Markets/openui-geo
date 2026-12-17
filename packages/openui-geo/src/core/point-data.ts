// Turns decoded point data into deck.gl binary attributes. Reads typed arrays only; a column is
// never converted with toArray(), so 200k rows make no per-row JS objects.
import type { PointData } from "./arrow";
import { GeoError } from "./errors";

export const DEFAULT_RADIUS_RANGE: [number, number] = [4, 16];
/** Radius used when the layer has no `radiusBy`. */
export const DEFAULT_POINT_RADIUS = 6;

export interface PointStyle {
  radiusBy?: string;
  radiusRange?: readonly [number, number];
  colorBy?: string;
}

export interface PointAttributes {
  length: number;
  /** Lon, lat pairs as Float32 for deck.gl (WebGL attributes are 32-bit). */
  positions: Float32Array;
  radii: Float32Array;
  /** RGBA per point. */
  colors: Uint8Array;
  /** Min and max of `radiusBy`, for the size legend. */
  radiusDomain?: [number, number];
}

/** Drawn for a null or NaN value: missing is shown as missing, never as zero. */
export const MISSING_COLOUR: [number, number, number, number] = [156, 163, 175, 255];
const POINT_ALPHA = 140; // matches the mockup's 0.55 fill opacity
const SEQUENTIAL = ["#dbe4ff", "#9bb0f5", "#5b74e6", "#3b4fd8", "#1e2a8f"];
const CATEGORICAL = ["#3b4fd8", "#0f766e", "#b45309", "#7c3aed", "#be185d", "#0369a1", "#4d7c0f", "#525252"];

/** Linear map from a value domain to a radius range. A flat domain uses the middle radius. */
export function radiusScale(domain: [number, number], range: readonly [number, number]): (v: number) => number {
  const [lo, hi] = domain;
  const [rmin, rmax] = range;
  if (!(hi > lo)) return () => (rmin + rmax) / 2;
  return (v) => rmin + ((v - lo) / (hi - lo)) * (rmax - rmin);
}

export function buildPointAttributes(pd: PointData, style: PointStyle): PointAttributes {
  const n = pd.length;
  const range = style.radiusRange ?? DEFAULT_RADIUS_RANGE;
  const positions = Float32Array.from(pd.positions);
  const radii = new Float32Array(n).fill(DEFAULT_POINT_RADIUS);
  const colors = new Uint8Array(4 * n);
  let radiusDomain: [number, number] | undefined;

  if (style.radiusBy !== undefined) {
    const values = numericOf(pd, style.radiusBy, "radiusBy");
    radiusDomain = domainOf(values);
    const scale = radiusScale(radiusDomain, range);
    for (let k = 0; k < n; k++) {
      const v = values[k]!;
      radii[k] = Number.isNaN(v) ? range[0] : scale(v);
    }
  }

  if (style.colorBy !== undefined) {
    const numeric = pd.numeric[style.colorBy];
    if (numeric) {
      const domain = domainOf(numeric);
      const ramp = SEQUENTIAL.map(hexToRgb);
      const scale = (v: number) => {
        const t = domain[1] > domain[0] ? (v - domain[0]) / (domain[1] - domain[0]) : 0.5;
        return ramp[Math.min(ramp.length - 1, Math.max(0, Math.floor(t * ramp.length)))]!;
      };
      for (let k = 0; k < n; k++) {
        const v = numeric[k]!;
        if (Number.isNaN(v)) {
          colors.set(MISSING_COLOUR, 4 * k);
        } else {
          const [r, g, b] = scale(v);
          colors.set([r, g, b, POINT_ALPHA], 4 * k);
        }
      }
    } else {
      const codes = categoryCodes(pd, style.colorBy);
      const palette = CATEGORICAL.map(hexToRgb);
      for (let k = 0; k < n; k++) {
        const c = codes[k]!;
        if (c < 0) {
          colors.set(MISSING_COLOUR, 4 * k);
        } else {
          const [r, g, b] = palette[c % palette.length]!;
          colors.set([r, g, b, POINT_ALPHA], 4 * k);
        }
      }
    }
  } else {
    for (let k = 0; k < n; k++) colors.set([59, 79, 216, POINT_ALPHA], 4 * k);
  }

  return { length: n, positions, radii, colors, radiusDomain };
}

function numericOf(pd: PointData, name: string, field: string): Float64Array {
  const values = pd.numeric[name];
  if (!values) throw new GeoError("invalid_response", `${field} "${name}" must be a number column`);
  return values;
}

/** Min and max over the finite values; NaN entries are skipped. */
function domainOf(values: Float64Array): [number, number] {
  let lo = Infinity;
  let hi = -Infinity;
  for (const v of values) {
    if (Number.isNaN(v)) continue;
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }
  return lo <= hi ? [lo, hi] : [0, 0];
}

/**
 * Category index per kept point, or -1 for null. Dictionary columns map each distinct entry once
 * (no string per row). Other string columns read `get` per row, which is the slow path.
 */
function categoryCodes(pd: PointData, name: string): Int32Array {
  const col = pd.table.getChild(name);
  if (!col) throw new GeoError("invalid_response", `Column "${name}" is not in the response`);
  const codesByRow = new Int32Array(pd.table.numRows).fill(-1);
  const labels = new Map<string, number>();
  const codeOf = (label: string) => {
    let c = labels.get(label);
    if (c === undefined) {
      c = labels.size;
      labels.set(label, c);
    }
    return c;
  };
  let row = 0;
  for (const data of col.data) {
    const dict = data.dictionary;
    const chunkCodes = dict ? new Int32Array(dict.length).fill(-2) : undefined;
    for (let i = 0; i < data.length; i++, row++) {
      if (!col.isValid(row)) continue;
      if (dict && chunkCodes) {
        const idx = Number((data.values as ArrayLike<number | bigint>)[data.offset + i]);
        if (chunkCodes[idx] === -2) chunkCodes[idx] = codeOf(String(dict.get(idx)));
        codesByRow[row] = chunkCodes[idx]!;
      } else {
        codesByRow[row] = codeOf(String(col.get(row)));
      }
    }
  }
  const out = new Int32Array(pd.length);
  for (let k = 0; k < pd.length; k++) out[k] = codesByRow[pd.rowIndex[k]!]!;
  return out;
}

function hexToRgb(hex: string): [number, number, number] {
  const v = parseInt(hex.slice(1), 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}
