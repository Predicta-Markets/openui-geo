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
