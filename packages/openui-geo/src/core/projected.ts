// The one projected look (OUG-27). Every layer and legend that marks projected values reads it here:
// one rule for "is the shown value projected", one set of line paints, one label suffix.
// A value is projected when `is_projected` is true for the period shown, never because of the
// dataset's kind alone. The kind is only the fallback while no period flags are known.
import { OBSERVED_OUTLINE, PROJECTED_OUTLINE } from "./palette";

/** One period of a projection: whether that period is a projection (`is_projected`). */
export interface PeriodFlag {
  period: number;
  is_projected: boolean;
}

/** The meta a layer registers so GeoMap and MapLegend can mark projected values. */
export interface LayerProjectedMeta {
  projected: boolean;
}

/** The text of the tag on the map and in the legend. */
export const PROJECTED_TAG_TEXT = "Projected";

/** Dashed outline for projected areas. */
export const PROJECTED_LINE_PAINT: { "line-color": string; "line-width": number; "line-dasharray": number[] } = {
  "line-color": PROJECTED_OUTLINE,
  "line-width": 1,
  "line-dasharray": [2, 2],
};

/** Solid outline for observed areas. */
export const OBSERVED_LINE_PAINT: { "line-color": string; "line-width": number } = {
  "line-color": OBSERVED_OUTLINE,
  "line-width": 0.75,
};

/** Adds ", projected" to a tooltip or aria text when the value is projected. */
export function projectedLabel(text: string, projected: boolean): string {
  return projected ? `${text}, projected` : text;
}

/** The latest period in the flags, or undefined when there are none. */
export function latestPeriod(flags: readonly PeriodFlag[]): number | undefined {
  let latest: number | undefined;
  for (const f of flags) if (latest === undefined || f.period > latest) latest = f.period;
  return latest;
}

/**
 * Whether the value shown for a period is projected. `flags` is one row per period, or undefined
 * while the periods are unknown (loading or failed); then `kindFallback` decides. With flags, the
 * period is the one shown, else the latest one, and a period missing from the flags is not projected.
 */
export function isProjectedFor(
  flags: readonly PeriodFlag[] | undefined,
  shownPeriod: number | undefined,
  kindFallback: boolean,
): boolean {
  if (flags === undefined) return kindFallback;
  const period = shownPeriod ?? latestPeriod(flags);
  if (period === undefined) return false;
  return flags.find((f) => f.period === period)?.is_projected ?? false;
}

/** The integer period of a TimeSlider selection ("2030" gives 2030), or undefined when it is not one. */
export function periodYear(selection: { value: string } | undefined): number | undefined {
  if (!selection || !/^-?\d+$/.test(selection.value)) return undefined;
  return Number(selection.value);
}
