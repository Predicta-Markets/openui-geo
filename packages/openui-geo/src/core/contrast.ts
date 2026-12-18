// Text contrast for labels drawn on map fills (WCAG 2.x). A label is drawn over a fill that the map
// draws at some opacity over the map background, so the contrast is measured on that composite,
// not on the raw fill. Pure functions; the colours come from palette.ts.
import { MAP_BACKGROUND, TEXT_DARK, TEXT_LIGHT } from "./palette";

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
 */
export function textColorFor(fill: string, opacity: number): string {
  const seen = composite(fill, opacity);
  return contrastRatio(TEXT_DARK, seen) >= contrastRatio(TEXT_LIGHT, seen) ? TEXT_DARK : TEXT_LIGHT;
}
