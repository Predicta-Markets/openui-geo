/**
 * The one palette for every colour VectorLayer and MapLegend draw. No other module holds a colour.
 * Values come from the mockups in docs/design/mockups (component sheet and map answer in chat)
 * and are checked by `palette.test.ts`. Colours are picked from these literal tables by class
 * count, never interpolated, so every colour that can be drawn is in this file and tested.
 *
 * Colour-blind method: deuteranopia is simulated with the Machado, Oliveira and Fernandes (2009)
 * matrix at severity 1.0, applied to linear sRGB. Colour distance is CIE76 ΔE in CIE L*a*b*
 * (D65) of the simulated colours. Checks, on the colours each table emits:
 * - sequential: each adjacent step differs by at least 8 L*;
 * - diverging: on each side the steps get lighter towards 0, by at least 8 L* each; adjacent
 *   colours across the whole ramp differ by ΔE 10; the darkest blue and the darkest orange
 *   differ by ΔE 20;
 * - categorical and no-data: every pair differs by ΔE 10;
 * - legend text reaches WCAG 4.5:1 on white.
 * The palette test also has a negative control: a red and a green (`#d62728`, `#2ca02c`) must fail
 * the ΔE 10 check, which proves the check can fail.
 *
 * Changes from the mockup values, and additions (old value, new value, reason):
 * - Categorical Water `#5b8fb0` changed to `#3d6f9a`. Reason: under deuteranopia it sat ΔE 5.2
 *   from Residential `#9b8bbf` (the check needs 10). Only this value changed; the new value is
 *   ΔE 18.2 from Residential and keeps contrast on white at 5.3:1.
 * - Addition: no-data `#9ca3af`. The architect's proposal was `#e5e7eb`, but under deuteranopia it
 *   sat ΔE 5.1 from the lightest sequential blue `#eff6fc` and 6.0 from the inner diverging blue
 *   `#dbe8f5` (the check needs 10). `#9ca3af` is at least ΔE 16.9 from every class colour.
 *   It is a mid grey, distinct from every class colour, and not a mockup value.
 */

/** Dashed outline around projected areas (mockup `#374151`). Only projected values get it. */
export const PROJECTED_OUTLINE = "#374151";
/** Solid outline around observed areas. */
export const OBSERVED_OUTLINE = "#ffffff";
/** Label text (mockup `#111827`). Dark text is used on every diverging fill; see contrast.ts. */
export const TEXT_DARK = "#111827";
/** Label halo, and the text colour where it wins on a dark fill (see contrast.ts). */
export const TEXT_LIGHT = "#ffffff";
/**
 * Last-resort label colour for mid-dark sequential fills, where neither TEXT_DARK nor TEXT_LIGHT
 * reaches 4.5:1 (the darkest blue at 0.8). Used only by `sequentialLabelColor` in contrast.ts, which
 * pairs it with a white halo.
 */
export const TEXT_BLACK = "#000000";
/** The map card's background. Fills are composited over it for the contrast checks. */
export const MAP_BACKGROUND = "#ffffff";

/** Legend text on white (mockup `#4b5563`, about 7.6:1). */
export const LEGEND_TEXT = "#4b5563";
/** Stronger legend text (mockup `#374151`, about 10.3:1). */
export const LEGEND_TEXT_STRONG = "#374151";
/** Fill for areas with no value, or a value no class or category covers. */
export const NO_DATA = "#9ca3af";
/** The mockup's neutral. The legend's "no change" tint; not a class colour on this card. */
export const DIVERGING_NEUTRAL = "#f4f1ea";

/**
 * Sequential blues, lightest to darkest, by class count. Each table keeps the lightest and the
 * darkest of the five mockup blues. 2 classes: the ends; 3: the ends and `#85bcdb`; 4: drop `#c6dbef`.
 */
export const SEQUENTIAL_BY_COUNT: Readonly<Record<2 | 3 | 4 | 5, readonly string[]>> = {
  2: ["#eff6fc", "#1d5c96"],
  3: ["#eff6fc", "#85bcdb", "#1d5c96"],
  4: ["#eff6fc", "#85bcdb", "#4292c6", "#1d5c96"],
  5: ["#eff6fc", "#c6dbef", "#85bcdb", "#4292c6", "#1d5c96"],
};

/**
 * Diverging blues for the classes below 0, from low to high. The class nearest 0 is the lightest
 * on its side; the darkest is used when there are two classes.
 */
export const DIVERGING_NEGATIVE_BY_COUNT: Readonly<Record<1 | 2, readonly string[]>> = {
  1: ["#dbe8f5"],
  2: ["#2f6fae", "#dbe8f5"],
};

/**
 * Diverging oranges for the classes above 0, from low to high (nearest 0 first). The darkest is
 * used whenever there are two or more classes.
 */
export const DIVERGING_POSITIVE_BY_COUNT: Readonly<Record<1 | 2 | 3 | 4, readonly string[]>> = {
  1: ["#f8dcc0"],
  2: ["#f8dcc0", "#b4501d"],
  3: ["#f8dcc0", "#f2b483", "#b4501d"],
  4: ["#f8dcc0", "#f2b483", "#e07b3f", "#b4501d"],
};

/** Categorical colours in assignment order. A fifth category is not supported on this card. */
export const CATEGORICAL = ["#7fa86b", "#9b8bbf", "#d9a441", "#3d6f9a"] as const;

/** The sequential colours for `count` classes (2 to 5). */
export function sequentialColors(count: number): string[] {
  const table = SEQUENTIAL_BY_COUNT[count as 2 | 3 | 4 | 5];
  if (!table) throw new RangeError("a sequential scale has 2 to 5 classes");
  return [...table];
}

/** The diverging colours: `negative` classes below 0 (1 or 2), then `positive` above (1 to 4). */
export function divergingColors(negative: number, positive: number): string[] {
  const neg = DIVERGING_NEGATIVE_BY_COUNT[negative as 1 | 2];
  const pos = DIVERGING_POSITIVE_BY_COUNT[positive as 1 | 2 | 3 | 4];
  if (!neg || !pos) throw new RangeError("a diverging scale has 1 or 2 classes below 0 and 1 to 4 above");
  return [...neg, ...pos];
}

/** The categorical colours for `count` categories (1 to 4), in order. */
export function categoricalColors(count: number): string[] {
  if (!Number.isInteger(count) || count < 1 || count > CATEGORICAL.length) {
    throw new RangeError(`a categorical scale holds 1 to ${CATEGORICAL.length} categories`);
  }
  return CATEGORICAL.slice(0, count);
}
