// Palette checks: legend contrast (WCAG 4.5:1) and a simulated deuteranopia check on the colours
// the tables emit at every allowed count. The method is in the header of palette.ts
// (Machado et al. 2009 at severity 1.0, CIE76 ΔE on simulated colours).
import { describe, expect, it } from "vitest";
import {
  CATEGORICAL,
  categoricalColors,
  DIVERGING_NEGATIVE_BY_COUNT,
  DIVERGING_POSITIVE_BY_COUNT,
  divergingColors,
  LEGEND_TEXT,
  LEGEND_TEXT_STRONG,
  NO_DATA,
  SEQUENTIAL_BY_COUNT,
  sequentialColors,
} from "./palette";

// Machado, Oliveira and Fernandes (2009), deuteranopia, severity 1.0, on linear RGB.
const DEUTERANOPIA = [
  [0.367322, 0.860646, -0.227968],
  [0.280085, 0.672501, 0.047413],
  [-0.01182, 0.04294, 0.968881],
];

const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);

function linearRgb(hex: string): number[] {
  return [1, 3, 5].map((i) => toLinear(parseInt(hex.slice(i, i + 2), 16) / 255));
}

/** Simulated colour (linear RGB clamped to the gamut) as CIE L*a*b*. */
function simulatedLab(hex: string): number[] {
  const [r, g, b] = linearRgb(hex);
  const sim = DEUTERANOPIA.map((row) => row[0]! * r! + row[1]! * g! + row[2]! * b!).map((v) =>
    Math.min(1, Math.max(0, v)),
  );
  return lab(sim);
}

function lab([r, g, b]: number[]): number[] {
  const X = (0.4124564 * r! + 0.3575761 * g! + 0.1804375 * b!) / 0.95047;
  const Y = 0.2126729 * r! + 0.7151522 * g! + 0.072175 * b!;
  const Z = (0.0193339 * r! + 0.119192 * g! + 0.9503041 * b!) / 1.08883;
  const f = (t: number) => (t > 216 / 24389 ? Math.cbrt(t) : ((24389 / 27) * t + 16) / 116);
  const fx = f(X);
  const fy = f(Y);
  const fz = f(Z);
  return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
}

const deltaE = (a: string, b: string) => {
  const [p, q] = [simulatedLab(a), simulatedLab(b)];
  return Math.hypot(p[0]! - q[0]!, p[1]! - q[1]!, p[2]! - q[2]!);
};
const lightness = (hex: string) => simulatedLab(hex)[0]!;

function luminance(hex: string): number {
  const [r, g, b] = linearRgb(hex);
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

/** Every pair of colours in `colors` differs by at least `min` ΔE. */
function everyPairApart(colors: readonly string[], min: number): void {
  for (let i = 0; i < colors.length; i++) {
    for (let j = i + 1; j < colors.length; j++) {
      expect(deltaE(colors[i]!, colors[j]!), `${colors[i]} and ${colors[j]}`).toBeGreaterThanOrEqual(min);
    }
  }
}

describe("legend text contrast", () => {
  it.each([LEGEND_TEXT, LEGEND_TEXT_STRONG])("%s reaches 4.5:1 on white", (hex) => {
    expect(contrast(hex, "#ffffff")).toBeGreaterThanOrEqual(4.5);
  });
});

describe("deuteranopia check on the colours each table emits (simulated)", () => {
  it.each([2, 3, 4, 5])("sequential, %i classes: each step differs by at least 8 L*", (count) => {
    const colors = sequentialColors(count);
    expect(colors).toHaveLength(count);
    for (let i = 0; i + 1 < colors.length; i++) {
      const dL = Math.abs(lightness(colors[i]!) - lightness(colors[i + 1]!));
      expect(dL, `${colors[i]} to ${colors[i + 1]}`).toBeGreaterThanOrEqual(8);
    }
  });

  it.each(Object.keys(DIVERGING_NEGATIVE_BY_COUNT).flatMap((n) => Object.keys(DIVERGING_POSITIVE_BY_COUNT).map((p) => [Number(n), Number(p)])))(
    "diverging, %i below 0 and %i above: sides get lighter towards 0 by at least 8 L* a step",
    (neg, pos) => {
      const colors = divergingColors(neg, pos);
      expect(colors).toHaveLength(neg + pos);
      const below = colors.slice(0, neg);
      const above = colors.slice(neg);
      // Below 0 the lightness rises towards 0; above 0 it falls away from 0.
      for (let i = 0; i + 1 < below.length; i++) {
        expect(lightness(below[i + 1]!) - lightness(below[i]!)).toBeGreaterThanOrEqual(8);
      }
      for (let i = 0; i + 1 < above.length; i++) {
        expect(lightness(above[i]!) - lightness(above[i + 1]!)).toBeGreaterThanOrEqual(8);
      }
      // Neighbours across the whole ramp, including across 0, are distinct.
      for (let i = 0; i + 1 < colors.length; i++) {
        expect(deltaE(colors[i]!, colors[i + 1]!), `${colors[i]} to ${colors[i + 1]}`).toBeGreaterThanOrEqual(10);
      }
      // The darkest blue and the darkest orange are far apart.
      expect(deltaE(colors[0]!, colors[colors.length - 1]!)).toBeGreaterThanOrEqual(20);
    },
  );

  it.each([1, 2, 3, 4])("categorical, %i categories: every pair differs by at least ΔE 10", (count) => {
    everyPairApart(categoricalColors(count), 10);
  });

  it("no-data differs by at least ΔE 10 from every class colour in every table", () => {
    const classColours = [
      ...Object.values(SEQUENTIAL_BY_COUNT).flat(),
      ...Object.values(DIVERGING_NEGATIVE_BY_COUNT).flat(),
      ...Object.values(DIVERGING_POSITIVE_BY_COUNT).flat(),
      ...CATEGORICAL,
    ];
    for (const c of classColours) {
      expect(deltaE(NO_DATA, c), `${NO_DATA} and ${c}`).toBeGreaterThanOrEqual(10);
    }
  });

  it("negative control: a red and a green pair fails the same ΔE 10 check", () => {
    expect(deltaE("#d62728", "#2ca02c")).toBeLessThan(10);
  });
});
