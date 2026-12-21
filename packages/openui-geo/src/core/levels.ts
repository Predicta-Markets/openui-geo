// Level switching for VectorLayer (OUG-32): pure functions, no React and no MapLibre objects.
// A VectorLayer with `levels` draws one boundary per level (coarse to fine). Zoom picks the level
// by a cross-fade in opacity, so the switch is a MapLibre expression and never a request.
//
// Rules (the decisions in the plan, 02-plan.md):
// - Each adjacent pair (coarse C, fine F) has a switch zoom Z. If F's catalog min_zoom is above
//   C's, Z is F's min_zoom; otherwise Z is the floor of the midpoint of the two windows' overlap.
//   Z is at least 1 above the previous switch in a chain, and Z + FADE must not pass F's max_zoom.
// - The fade band is [Z, Z + FADE]. Opacity is BASE_OPACITY at the coarse side and 0 at the fine side
//   before the band, the reverse after it. Only the coarse level's max zoom is widened to Z + FADE.
//   The finest level has no layer max zoom, so it stays drawn (overzoomed) when zoomed in.
// - Opacity is never interpolated below a level's own min zoom, so the fine tiles exist for the whole band.
import { GeoError } from "./errors";
import type { VectorFilter } from "./filter";
import { colorFor, type Scale } from "./scale";

/** Opacity of a level's fill and outline at full strength (as the single-level fill is). */
export const BASE_OPACITY = 0.8;
/** Length of the cross-fade band, in zoom levels. */
export const FADE = 0.5;
/** Most areas one level may draw. Above this the rows are refused, not truncated. */
export const MAX_LEVEL_CODES = 5000;

/** One catalog entry of a boundary, as `GET /v1/boundaries` returns it (OUG-32 fields). */
export interface LevelInfo {
  id: string;
  minZoom: number;
  maxZoom: number;
  codeField: string;
  /** Null when the catalog has no name column: tooltips then show the level title, never a code. */
  nameField: string | null;
  /** The plural display title, such as "Wards". */
  title: string;
  vintage: string;
  parent: string | null;
}

/** A level with its switch zooms and layer windows. */
export interface LevelPlan extends LevelInfo {
  /** The switch zoom from the next coarser level into this one (undefined for the coarsest). */
  fadeIn?: number;
  /** The switch zoom from this level into the next finer one (undefined for the finest). */
  fadeOut?: number;
  /** The layer's minzoom: the switch in from the coarser level, or the catalog min for the coarsest. */
  minzoom: number;
  /**
   * The layer's maxzoom: the switch out to the finer level plus FADE. Undefined for the finest level:
   * its source overzooms past the catalog max_zoom, so the finest areas stay drawn when zoomed in
   * (a MapLibre layer is hidden at zoom >= its maxzoom). The catalog max_zoom only bounds the fade.
   */
  maxzoom?: number;
  /** True for every level except the finest: its values are a roll-up of the finest dataset. */
  coarse: boolean;
}

function invalid(message: string): GeoError {
  return new GeoError("invalid_props", message);
}

/**
 * The switch zoom between a coarse and a fine window, before the chain rule. The fine window's own
 * minimum wins when it starts above the coarse one, so the fine level is never drawn below its
 * tiles; otherwise the midpoint of the overlap, rounded down (0 to 12 gives 6).
 */
export function pairSwitchZoom(coarse: LevelInfo, fine: LevelInfo): number {
  if (fine.minZoom > coarse.minZoom) return fine.minZoom;
  const lo = Math.max(coarse.minZoom, fine.minZoom);
  const hi = Math.min(coarse.maxZoom, fine.maxZoom);
  return Math.floor((lo + hi) / 2);
}

/**
 * The plan of a single level, for a keyed table drawn on its own boundary (OUG-43). No switch and
 * no cross-fade: the layer is drawn over the level's own zoom window, at full opacity.
 */
export function planSingleLevel(info: LevelInfo): LevelPlan {
  return {
    ...info,
    coarse: false,
    fadeIn: undefined,
    fadeOut: undefined,
    minzoom: info.minZoom,
    maxzoom: undefined,
  };
}

/**
 * Orders the levels coarse to fine and plans their switches and windows. `levels` must be a parent
 * chain of 2 to 4 boundaries of one vintage, given coarsest first. Throws GeoError `invalid_props`
 * for anything else, including a switch whose cross-fade would pass the fine level's max zoom.
 */
export function planLevels(levels: readonly LevelInfo[]): LevelPlan[] {
  const n = levels.length;
  if (n < 2 || n > 4) throw invalid("A layer takes 2 to 4 levels, coarse to fine.");
  const ids = new Set(levels.map((l) => l.id));
  if (ids.size !== n) throw invalid("Each level may appear once in levels.");
  const vintage = levels[0]!.vintage;
  for (let i = 0; i < n; i++) {
    const level = levels[i]!;
    if (level.vintage !== vintage) {
      throw invalid(`The levels differ in vintage: ${level.id} is ${level.vintage}, ${levels[0]!.id} is ${vintage}.`);
    }
    if (i > 0 && level.parent !== levels[i - 1]!.id) {
      throw invalid(`${level.id} is not a child of ${levels[i - 1]!.id}, so levels must run coarse to fine along parent links.`);
    }
  }

  const switches: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    const coarse = levels[i]!;
    const fine = levels[i + 1]!;
    let z = pairSwitchZoom(coarse, fine);
    if (i > 0) z = Math.max(z, switches[i - 1]! + 1);
    if (z + FADE > fine.maxZoom) {
      throw invalid(
        `The switch from ${coarse.id} to ${fine.id} is at zoom ${z}, and its cross-fade would pass ${fine.id}'s max zoom ${fine.maxZoom}. Raise the max zoom or move the levels apart.`,
      );
    }
    switches.push(z);
  }

  return levels.map((level, k) => ({
    ...level,
    coarse: k < n - 1,
    fadeIn: k > 0 ? switches[k - 1] : undefined,
    fadeOut: k < n - 1 ? switches[k] : undefined,
    minzoom: k === 0 ? level.minZoom : switches[k - 1]!,
    maxzoom: k === n - 1 ? undefined : switches[k]! + FADE,
  }));
}

/** The opacity stops of one level: (zoom, opacity) pairs in ascending zoom order. */
export function opacityStops(plan: LevelPlan): [number, number][] {
  const stops: [number, number][] = [];
  if (plan.fadeIn !== undefined) {
    stops.push([plan.fadeIn, 0], [plan.fadeIn + FADE, BASE_OPACITY]);
  }
  if (plan.fadeOut !== undefined) {
    stops.push([plan.fadeOut, BASE_OPACITY], [plan.fadeOut + FADE, 0]);
  }
  return stops;
}

/**
 * The opacity of one level as a MapLibre expression over zoom. The stops are strictly ascending:
 * a level's fade-in ends before its fade-out starts, because each switch is at least 1 above the last.
 * A level with no stops (a single level, see planSingleLevel) has a constant opacity: MapLibre rejects
 * an `interpolate` with no stops, so the number is returned instead.
 */
export function opacityExpression(plan: LevelPlan): unknown {
  const stops = opacityStops(plan);
  if (stops.length === 0) return BASE_OPACITY;
  return ["interpolate", ["linear"], ["zoom"], ...stops.flat()];
}

/** The opacity of one level at a zoom, as the expression gives it. Zero outside the layer window. */
export function opacityAt(plan: LevelPlan, zoom: number): number {
  if (zoom < plan.minzoom || (plan.maxzoom !== undefined && zoom >= plan.maxzoom)) return 0;
  const stops = opacityStops(plan);
  if (stops.length === 0) return BASE_OPACITY;
  if (zoom <= stops[0]![0]) return stops[0]![1];
  for (let i = 1; i < stops.length; i++) {
    const [z1, o1] = stops[i]!;
    const [z0, o0] = stops[i - 1]!;
    if (zoom <= z1) return o0 + ((o1 - o0) * (zoom - z0)) / (z1 - z0);
  }
  return stops[stops.length - 1]![1];
}

/**
 * The index of the level that shows at a zoom: the one with the most opacity. At a tie (the middle
 * of a band, where both are half-faded) the finer level wins, so the legend never names a coarser
 * level when the finer one is as visible.
 */
export function levelIndexAt(plans: readonly LevelPlan[], zoom: number): number {
  let best = 0;
  let bestOpacity = -1;
  plans.forEach((p, i) => {
    const o = opacityAt(p, zoom);
    // A tie within rounding counts as a tie: the finer level (later in the list) wins.
    if (o >= bestOpacity - 1e-9) {
      best = i;
      bestOpacity = o;
    }
  });
  return best;
}

/** The colour expression for one level's areas, from its values keyed by the code (see `colorFor`). */
export function colorByCodeExpression(codeField: string, values: ReadonlyMap<string, unknown>, scale: Scale): unknown[] | string {
  if (values.size > MAX_LEVEL_CODES) {
    throw new GeoError("row_limit", `A level has ${values.size} areas. A layer draws at most ${MAX_LEVEL_CODES}.`);
  }
  if (values.size === 0) return scale.noData;
  const pairs: unknown[] = [];
  for (const [code, value] of values) pairs.push(code, colorFor(scale, value));
  return ["match", ["to-string", ["get", codeField]], ...pairs, scale.noData];
}

/**
 * Whether a row passes the layer's simple filter (the same conditions as `filterExpression`, on
 * the rows instead of the tiles). A row that fails gets the no-data fill.
 */
export function rowPasses(filter: VectorFilter | undefined, row: Record<string, unknown>): boolean {
  if (!filter) return true;
  const v = row[filter.column];
  const value = filter.value;
  switch (filter.op) {
    case "in":
      return Array.isArray(value) && value.some((x) => x === v);
    case "eq":
      return v === value;
    case "ne":
      return v !== value;
    case "lt":
      return typeof v === "number" && typeof value === "number" && v < value;
    case "lte":
      return typeof v === "number" && typeof value === "number" && v <= value;
    case "gt":
      return typeof v === "number" && typeof value === "number" && v > value;
    case "gte":
      return typeof v === "number" && typeof value === "number" && v >= value;
  }
}
