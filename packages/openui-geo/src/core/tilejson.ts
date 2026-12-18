// The one module that reads geo-server's TileJSON (`GET /v1/tiles/{id}.json`). It is the only
// place that knows the TileJSON shape. VectorLayer hands `tiles` to MapLibre exactly as the
// server gave them: no URL is built here, and no signature is added or stripped (OUG-10 signs
// the tile URLs on signed hosts). If OUG-10's real TileJSON differs from its plan, change it here.
import { GeoError } from "./errors";

export interface TileJsonVectorLayer {
  id: string;
  fields?: Record<string, string>;
  minzoom?: number;
  maxzoom?: number;
}

export interface TileJson {
  tiles: string[];
  bounds?: [number, number, number, number];
  minzoom?: number;
  maxzoom?: number;
  vector_layers?: TileJsonVectorLayer[];
  [key: string]: unknown;
}

/** A MapLibre vector source built from a TileJSON. */
export interface TileSourceSpec {
  type: "vector";
  tiles: string[];
  bounds?: [number, number, number, number];
  minzoom?: number;
  maxzoom?: number;
}

/** A MapLibre raster source built from a raster TileJSON. */
export interface RasterSourceSpec {
  type: "raster";
  tiles: string[];
  tileSize: 256;
  bounds?: [number, number, number, number];
  minzoom?: number;
  maxzoom?: number;
}

/** The raster query parameters geo-server accepts on `GET /v1/tiles/{id}.json`. */
export interface RasterTileJsonParams {
  colormap?: string;
  /** `min,max` in data units, plain decimals (see `rescaleParam`). */
  rescale?: string;
  /** A band expression such as `(b2-b1)/(b2+b1)`. */
  expression?: string;
}

const RASTER_PARAM_KEYS = ["colormap", "rescale", "expression"] as const;

/**
 * The query string for the raster parameters that are set, in a fixed order, so the same
 * parameters always give the same URL and cache key. Empty when none is set.
 */
export function tileJsonQuery(params: RasterTileJsonParams = {}): string {
  const entries = RASTER_PARAM_KEYS.filter((k) => params[k] !== undefined && params[k] !== "").map(
    (k) => [k, params[k]!] as [string, string],
  );
  return new URLSearchParams(entries).toString();
}

/**
 * A number written in plain decimal notation, never exponent form: geo-server rejects `e` and any
 * number over 32 characters in `rescale`. `1e-7` gives `0.0000001`, `1e21` a 22-digit string.
 */
export function formatRescaleNumber(n: number): string {
  if (!Number.isFinite(n)) throw new GeoError("invalid_props", "Range values must be finite numbers");
  const s = String(n);
  const m = /^(-?)(\d+)(?:\.(\d+))?e([+-]\d+)$/.exec(s);
  if (!m) return s;
  const [, sign, intPart, frac = "", expStr] = m;
  const digits = intPart! + frac;
  const point = intPart!.length + Number(expStr);
  let out: string;
  if (point <= 0) out = `0.${"0".repeat(-point)}${digits}`;
  else if (point >= digits.length) out = digits + "0".repeat(point - digits.length);
  else out = `${digits.slice(0, point)}.${digits.slice(point)}`;
  return sign + out;
}

/** The `rescale` value for a `[min, max]` range: `min,max` in plain decimals. */
export function rescaleParam(range: readonly [number, number]): string {
  return `${formatRescaleNumber(range[0])},${formatRescaleNumber(range[1])}`;
}

export interface TileLayerInfo {
  /** The MapLibre `source-layer` to draw. */
  sourceLayer: string;
  /** Column names the tiles carry. */
  fields: readonly string[];
}

/** The MapLibre source for a TileJSON. `tiles` is the server's array, unchanged. */
export function toSource(tilejson: TileJson): TileSourceSpec {
  if (!Array.isArray(tilejson.tiles) || tilejson.tiles.length === 0) {
    throw new GeoError("invalid_response", "The tile description lists no tile URLs");
  }
  const source: TileSourceSpec = { type: "vector", tiles: tilejson.tiles };
  if (tilejson.bounds) source.bounds = tilejson.bounds;
  if (tilejson.minzoom !== undefined) source.minzoom = tilejson.minzoom;
  if (tilejson.maxzoom !== undefined) source.maxzoom = tilejson.maxzoom;
  return source;
}

/**
 * The MapLibre raster source for a raster TileJSON. It needs no `vector_layers`; `tiles` is the
 * server's array, unchanged, with the colormap, rescale and expression already in the URL.
 */
export function toRasterSource(tilejson: TileJson): RasterSourceSpec {
  if (!Array.isArray(tilejson.tiles) || tilejson.tiles.length === 0) {
    throw new GeoError("invalid_response", "The tile description lists no tile URLs");
  }
  const source: RasterSourceSpec = { type: "raster", tiles: tilejson.tiles, tileSize: 256 };
  if (tilejson.bounds) source.bounds = tilejson.bounds;
  if (tilejson.minzoom !== undefined) source.minzoom = tilejson.minzoom;
  if (tilejson.maxzoom !== undefined) source.maxzoom = tilejson.maxzoom;
  return source;
}

/** The first vector layer's name and fields. A layer cannot be drawn without them. */
export function tileLayerInfo(tilejson: TileJson): TileLayerInfo {
  const first = tilejson.vector_layers?.[0];
  if (!first) throw new GeoError("invalid_response", "The tile description names no vector layer");
  return { sourceLayer: first.id, fields: Object.keys(first.fields ?? {}) };
}

/**
 * A readable problem when a column the layer needs is missing from the tiles, or undefined.
 * The message names the missing column and the columns the tiles do carry.
 */
export function missingColumn(info: TileLayerInfo, columns: readonly string[]): string | undefined {
  const missing = columns.find((c) => !info.fields.includes(c));
  if (missing === undefined) return undefined;
  const have = info.fields.length ? info.fields.join(", ") : "none";
  return `The tiles have no column "${missing}". Columns in the tiles: ${have}.`;
}
