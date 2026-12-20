// UncertaintyLayer's pure parts: the relative width of each area's low to high range, the threshold
// that makes an area "wide", the hatch image, and the MapLibre bundle. No React, no network. The
// ranges come from projection-adapter.ts (rule 3); the model never sends them (rule 1).
import type * as maplibregl from "maplibre-gl";
import { hexToRgb } from "./contrast";
import { GeoError } from "./errors";
import type { AreaRange, GeometryRef } from "./projection-adapter";
import { missingColumn, tileLayerInfo, toSource, type TileJson, type TileSourceSpec } from "./tilejson";

/** How wide areas are shown: hatched, or faded out of the ChangeLayer colours. */
export type UncertaintyStyle = "hatch" | "fade";

/** The quantile of the relative widths that sets the default threshold (the upper quartile). */
export const DEFAULT_QUANTILE = 0.75;
/** The fade overlay's opacity for the widest area. Narrower areas fade in proportion to their width. */
export const FADE_MAX_OPACITY = 0.6;
/** The hatch image's name in the MapLibre style. The layer's `fill-pattern` refers to it. */
export const HATCH_IMAGE_ID = "openui-geo-uncertainty-hatch";
/** The hatch stroke colour, as in the mockup. */
export const HATCH_COLOR = "#1f2937";
/**
 * The stroke's alpha. The mockup uses 0.5, but then the dark label on the darkest blue fill falls to
 * 4.27:1 averaged over the tile, under the 4.5:1 bar. 0.3 still misses it on the darkest orange (4.47:1),
 * and 0.25 is the strongest that clears every ramp fill (4.55:1). See contrast.test.ts.
 */
export const HATCH_ALPHA = 0.25;
/** The hatch tile, in pixels, and the width of each diagonal stroke within it. */
export const HATCH_TILE = 8;
export const HATCH_STROKE = 2;
/** The share of the tile the strokes cover. The eye sees the tile's average colour, not a single stroke. */
export const HATCH_COVERAGE = HATCH_STROKE / HATCH_TILE;

/** Legend metadata a visible UncertaintyLayer registers. MapLegend reads it for the key. */
export interface UncertaintyMeta {
  kind: "uncertainty";
  style: UncertaintyStyle;
}

export function isUncertaintyMeta(meta: unknown): meta is UncertaintyMeta {
  return typeof meta === "object" && meta !== null && (meta as { kind?: unknown }).kind === "uncertainty";
}

/**
 * The width of one area's range relative to its value: (high − low) / |value|. Undefined when the
 * value is 0 (the ratio is not defined there, so the area is skipped and never hatched).
 */
export function relativeWidth(range: AreaRange): number | undefined {
  if (range.value === 0) return undefined;
  const width = Math.abs(range.high - range.low) / Math.abs(range.value);
  return Number.isFinite(width) ? width : undefined;
}

/** The relative width of every area that has one, by join key. */
export function relativeWidths(ranges: ReadonlyMap<string, AreaRange>): Map<string, number> {
  const out = new Map<string, number>();
  for (const [key, range] of ranges) {
    const width = relativeWidth(range);
    if (width !== undefined) out.set(key, width);
  }
  return out;
}

/**
 * The q-quantile of sorted values, with linear interpolation between the two nearest ranks (numpy's
 * default method). `sorted` must be ascending and non-empty.
 */
export function quantile(sorted: readonly number[], q: number): number {
  const pos = q * (sorted.length - 1);
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  return sorted[lo]! + (pos - lo) * (sorted[hi]! - sorted[lo]!);
}

/**
 * The default threshold: the upper quartile (75th percentile, linear interpolation) of the relative
 * widths. Undefined when no area has a width. When every width is equal, the threshold is that width,
 * so nothing is strictly wider and nothing is hatched.
 */
export function defaultThreshold(widths: Iterable<number>): number | undefined {
  const sorted = [...widths].sort((a, b) => a - b);
  if (sorted.length === 0) return undefined;
  return quantile(sorted, DEFAULT_QUANTILE);
}

/** The keys of the areas wide enough to hatch: a width strictly above the threshold. */
export function hatchedKeys(widths: ReadonlyMap<string, number>, threshold: number): string[] {
  return [...widths].filter(([, w]) => w > threshold).map(([key]) => key);
}

/** The fade overlay's opacity for one width: proportional to the width up to `max`, then capped. */
export function fadeOpacity(width: number, max: number): number {
  if (!(max > 0) || !(width > 0)) return 0;
  return Math.min(1, width / max) * FADE_MAX_OPACITY;
}

/** White at the given alpha: the fade overlay's colour for one area. */
export function fadeColor(opacity: number): string {
  return `rgba(255, 255, 255, ${Number(opacity.toFixed(4))})`;
}

/**
 * The hatch tile as raw RGBA bytes: diagonal strokes at 45 degrees. Built without a canvas, so it
 * works in tests (jsdom has no canvas). The tile repeats seamlessly because the pattern depends only
 * on (x + y) modulo the tile size.
 */
export function hatchImage(): { width: number; height: number; data: Uint8Array } {
  const size = HATCH_TILE;
  const [r, g, b] = hexToRgb(HATCH_COLOR);
  const rgba = [r, g, b, Math.round(HATCH_ALPHA * 255)];
  const data = new Uint8Array(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      if ((x + y) % size >= HATCH_STROKE) continue;
      data.set(rgba, (y * size + x) * 4);
    }
  }
  return { width: size, height: size, data };
}

export interface UncertaintyBundle {
  sources: Record<string, TileSourceSpec>;
  layers: maplibregl.LayerSpecification[];
  /** The relative width of each area, by join key. Empty when the period has no ranges. */
  widths: Map<string, number>;
  /** The threshold used: the explicit one, else the default. Undefined when there are no widths. */
  threshold?: number;
  /** The keys that are hatched (hatch style only). */
  hatched: string[];
}

/**
 * The MapLibre source and layers for one UncertaintyLayer. Hatch: a fill with the hatch pattern,
 * filtered to the wide areas. Fade: a white fill whose opacity grows with each area's width. With
 * no ranges (an observed period), there are no layers and no error. Throws a GeoError
 * (`invalid_props`) when the tiles lack the join column.
 */
export function buildUncertaintyBundle(input: {
  id: string;
  geometry: GeometryRef;
  tilejson: TileJson;
  ranges: ReadonlyMap<string, AreaRange>;
  style: UncertaintyStyle;
  threshold?: number;
}): UncertaintyBundle {
  const { id, geometry, tilejson, ranges, style, threshold: explicit } = input;
  const info = tileLayerInfo(tilejson);
  const problem = missingColumn(info, [geometry.key]);
  if (problem) throw new GeoError("invalid_props", problem);

  const sources: Record<string, TileSourceSpec> = { [id]: toSource(tilejson) };
  const widths = relativeWidths(ranges);
  if (widths.size === 0) return { sources, layers: [], widths, hatched: [] };

  const threshold = explicit ?? defaultThreshold(widths.values());
  const hatched = hatchedKeys(widths, threshold!);
  const keyGet = ["get", geometry.key];
  const common = { source: id, "source-layer": info.sourceLayer };
  const layers: maplibregl.LayerSpecification[] = [];

  if (style === "hatch") {
    layers.push({
      id: `${id}-hatch`,
      type: "fill",
      ...common,
      filter: ["in", keyGet, ["literal", hatched]] as unknown as maplibregl.FilterSpecification,
      paint: { "fill-pattern": HATCH_IMAGE_ID },
    });
  } else {
    // The fade is the alpha of a white fill, set per area in fill-color. fill-opacity stays a number:
    // GeoMap scales a numeric opacity by the layer's opacity, and it cannot scale an expression.
    const max = Math.max(...widths.values());
    const pairs = [...widths].flatMap(([key, w]) => [key, fadeColor(fadeOpacity(w, max))]);
    layers.push({
      id: `${id}-fade`,
      type: "fill",
      ...common,
      paint: {
        "fill-color": ["match", keyGet, ...pairs, fadeColor(0)] as unknown as maplibregl.ExpressionSpecification,
        "fill-opacity": 1,
      },
    });
  }
  return { sources, layers, widths, threshold, hatched };
}
