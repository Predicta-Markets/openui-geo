// Text contrast for labels drawn on map fills (WCAG 2.x). A label is drawn over a fill that the map
// draws at some opacity over the map background, so the contrast is measured on that composite,
// not on the raw fill. Pure functions; the colours come from palette.ts.
import { MAP_BACKGROUND, TEXT_BLACK, TEXT_DARK, TEXT_LIGHT } from "./palette";

/** The red, green and blue channels of a `#rrggbb` colour. */
export function hexToRgb(hex: string): [number, number, number] {
  const m = /^#([0-9a-f]{6})$/i.exec(hex);
  if (!m) throw new RangeError(`"${hex}" is not a #rrggbb colour`);
  const n = Number.parseInt(m[1]!, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** WCAG relative luminance of a colour. */
export function relativeLuminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio between two colours, from 1 to 21. */
export function contrastRatio(a: string, b: string): number {
  const la = relativeLuminance(a);
  const lb = relativeLuminance(b);
  const [hi, lo] = la > lb ? [la, lb] : [lb, la];
  return (hi + 0.05) / (lo + 0.05);
}

/** `fill` drawn at `opacity` over `background`, as the colour the eye sees. */
export function composite(fill: string, opacity: number, background: string = MAP_BACKGROUND): string {
  const f = hexToRgb(fill);
  const b = hexToRgb(background);
  const mixed = f.map((c, i) => Math.round(c * opacity + b[i]! * (1 - opacity)));
  return `#${mixed.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

/**
 * The label colour for text over a fill drawn at `opacity`: whichever of TEXT_DARK and TEXT_LIGHT
 * gives the higher contrast on the composite. The map draws a halo of the other colour under it.
 * Not safe for sequential fills: use `sequentialLabelColor` (a colour only) or `labelStyleFor`
 * (a colour and, where needed, a chip) there.
 */
export function textColorFor(fill: string, opacity: number): string {
  const seen = composite(fill, opacity);
  return contrastRatio(TEXT_DARK, seen) >= contrastRatio(TEXT_LIGHT, seen) ? TEXT_DARK : TEXT_LIGHT;
}

/** A label colour and, when the colour alone is not enough, the solid chip it sits on. */
export interface LabelStyle {
  /** The text colour (always `textColorFor` the fill and opacity). */
  color: string;
  /**
   * `null` when `color` reaches 4.5:1 on the composite fill. Otherwise the opposite label colour,
   * drawn as a solid chip behind the text. The chip is always TEXT_DARK or TEXT_LIGHT, so
   * `color` on the chip is at least 17:1 (white on `#111827`). A label on the chip reaches 4.5:1 by construction.
   */
  chip: string | null;
}

/**
 * The label for text over a fill drawn at `opacity`, guaranteed to reach 4.5:1. It never changes the
 * fill. Components that label fills use this rather than `textColorFor` alone, so a sequential darkest
 * blue such as `#1d5c96` at 0.8 (4.07:1 dark, 4.36:1 white) gets a solid chip instead of a label that
 * fails. ChangeLayer keeps `textColorFor` because its labels sit on the fill with a halo.
 * A label on a chip is a different look from a plain label: the card that renders the labels decides it.
 */
export function labelStyleFor(fill: string, opacity: number): LabelStyle {
  const color = textColorFor(fill, opacity);
  if (contrastRatio(color, composite(fill, opacity)) >= 4.5) return { color, chip: null };
  return { color, chip: color === TEXT_DARK ? TEXT_LIGHT : TEXT_DARK };
}

/**
 * The label colour for text over a sequential fill drawn at `opacity`. Use this, not `textColorFor`,
 * for any sequential fill: `textColorFor` only chooses between dark and light, and the darkest
 * sequential blue at 0.8 fails 4.5:1 with both. This returns the `textColorFor` colour when it
 * reaches 4.5:1 on the composite; otherwise the best of TEXT_DARK, TEXT_LIGHT and TEXT_BLACK.
 * TEXT_BLACK is the one case that needs a halo: draw a white halo (TEXT_LIGHT) with it, not the
 * dark one. Black or white always reaches about 4.58:1 on any colour, so a passing colour exists
 * at every opacity from 0 to 1. `labelStyleFor` is the alternative that keeps TEXT_DARK and
 * TEXT_LIGHT and adds a solid chip instead.
 */
export function sequentialLabelColor(fill: string, opacity: number): string {
  const seen = composite(fill, opacity);
  const first = textColorFor(fill, opacity);
  if (contrastRatio(first, seen) >= 4.5) return first;
  let best = TEXT_DARK;
  for (const candidate of [TEXT_LIGHT, TEXT_BLACK]) {
    if (contrastRatio(candidate, seen) > contrastRatio(best, seen)) best = candidate;
  }
  return best;
}
