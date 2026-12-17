/**
 * The one palette for every colour ramp VectorLayer and MapLegend draw. No other module
 * holds a ramp colour. Values come from the mockups in docs/design/mockups (component sheet
 * and map answer in chat); `palette.test.ts` checks them.
 *
 * Colour-blind method: deuteranopia is simulated with the Machado, Oliveira and Fernandes
 * (2009) matrix at severity 1.0, applied to linear sRGB. Colour distance is CIE76 ΔE in
 * CIE L*a*b* (D65) of the simulated colours. Checks:
 * - each adjacent sequential step differs by at least 8 L* in the simulated colours;
 * - each adjacent diverging or categorical pair differs by at least ΔE 10 in simulated colours;
 * - legend text reaches WCAG 4.5:1 on white.
 * The test also has a negative control: a red and a green pair (`#d62728`, `#2ca02c`) must fail
 * the ΔE 10 check, which proves the check can fail.
 *
 * Changes from the mockup values (old value, new value, reason):
 * - Categorical Water `#5b8fb0` changed to `#3d6f9a`. Reason: under deuteranopia it sat ΔE 5.2
 *   from Residential `#9b8bbf` (the check needs 10). Only this value changed; the new value is
 *   ΔE 18.2 from Residential and keeps contrast on white at 5.3:1.
 */

/** Legend text on white (mockup `#4b5563`, about 7.6:1). */
export const LEGEND_TEXT = "#4b5563";
/** Stronger legend text (mockup `#374151`, about 10.3:1). */
export const LEGEND_TEXT_STRONG = "#374151";
/** Fill for features with no value in the column (mockup map ground). */
export const NO_DATA = "#eceef1";

/** Sequential blues, lightest to darkest. */
export const SEQUENTIAL = ["#eff6fc", "#c6dbef", "#85bcdb", "#4292c6", "#1d5c96"] as const;

/** Diverging blue side, outermost (most negative) to innermost (next to zero). */
export const DIVERGING_NEGATIVE = ["#2f6fae", "#85bcdb", "#dbe8f5"] as const;

/** Diverging orange side, innermost (next to zero) to outermost (most positive). */
export const DIVERGING_POSITIVE = ["#f8dcc0", "#f2b483", "#b4501d"] as const;

/** Categorical colours in assignment order. */
export const CATEGORICAL = ["#7fa86b", "#9b8bbf", "#d9a441", "#3d6f9a"] as const;

/**
 * Colours for `count` steps along `stops`. One step takes the first stop. Two or more steps
 * are evenly spaced over the stops, interpolated in sRGB between the palette's own hex values.
 */
export function rampAt(stops: readonly string[], count: number): string[] {
  if (count < 1) throw new RangeError("A ramp needs at least one step");
  if (count === 1) return [stops[0]!];
  return Array.from({ length: count }, (_, i) => {
    const t = (i * (stops.length - 1)) / (count - 1);
    const lo = Math.floor(t);
    const hi = Math.min(lo + 1, stops.length - 1);
    return mix(stops[lo]!, stops[hi]!, t - lo);
  });
}

/** Colours for a diverging scale with `negative` classes below zero and `positive` above it. */
export function divergingColors(negative: number, positive: number): string[] {
  return [...rampAt(DIVERGING_NEGATIVE, negative), ...rampAt(DIVERGING_POSITIVE, positive)];
}

function mix(a: string, b: string, t: number): string {
  const pa = rgb(a);
  const pb = rgb(b);
  return (
    "#" +
    pa
      .map((v, i) => Math.round(v + (pb[i]! - v) * t).toString(16).padStart(2, "0"))
      .join("")
  );
}

function rgb(hex: string): number[] {
  return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
}
