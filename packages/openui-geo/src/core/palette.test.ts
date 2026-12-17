// Palette checks: legend contrast (WCAG 4.5:1) and a simulated deuteranopia check.
// The method is described in the header of palette.ts (Machado et al. 2009, CIE76 ΔE).
import { describe, expect, it } from "vitest";
import { CATEGORICAL, DIVERGING_NEGATIVE, DIVERGING_POSITIVE, LEGEND_TEXT, LEGEND_TEXT_STRONG, SEQUENTIAL } from "./palette";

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
function simulatedLab(hex: string): [number, number, number] {
  const [r, g, b] = linearRgb(hex);
  const sim = DEUTERANOPIA.map((row) => row[0]! * r! + row[1]! * g! + row[2]! * b!).map((v) =>
    Math.min(1, Math.max(0, v)),
  );
  return lab(sim);
}

function lab([r, g, b]: number[]): [number, number, number] {
  const X = (0.4124564 * r! + 0.3575761 * g! + 0.1804375 * b!) / 0.95047;
  const Y = 0.2126729 * r! + 0.7151522 * g! + 0.072175 * b!;
  const Z = (0.0193339 * r! + 0.119192 * g! + 0.9503041 * b!) / 1.08883;
  const f = (t: number) => (t > 216 / 24389 ? Math.cbrt(t) : ((24389 / 27) * t + 16) / 116);
  const fx = f(X);
  const fy = f(Y);
  const fz = f(Z);
  return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
}

const deltaE = (a: number[], b: number[]) => Math.hypot(a[0]! - b[0]!, a[1]! - b[1]!, a[2]! - b[2]!);

function luminance(hex: string): number {
  const [r, g, b] = linearRgb(hex);
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

describe("legend text contrast", () => {
  it.each([LEGEND_TEXT, LEGEND_TEXT_STRONG])("%s reaches 4.5:1 on white", (hex) => {
    expect(contrast(hex, "#ffffff")).toBeGreaterThanOrEqual(4.5);
  });
});

describe("deuteranopia check (simulated)", () => {
  it("each adjacent sequential step differs by at least 8 L*", () => {
    for (let i = 0; i + 1 < SEQUENTIAL.length; i++) {
      const dL = Math.abs(simulatedLab(SEQUENTIAL[i]!)[0] - simulatedLab(SEQUENTIAL[i + 1]!)[0]);
      expect(dL, `${SEQUENTIAL[i]} to ${SEQUENTIAL[i + 1]}`).toBeGreaterThanOrEqual(8);
    }
  });

  it("each adjacent diverging colour differs by at least ΔE 10", () => {
    const ramp = [...DIVERGING_NEGATIVE, ...DIVERGING_POSITIVE];
    for (let i = 0; i + 1 < ramp.length; i++) {
      const d = deltaE(simulatedLab(ramp[i]!), simulatedLab(ramp[i + 1]!));
      expect(d, `${ramp[i]} to ${ramp[i + 1]}`).toBeGreaterThanOrEqual(10);
    }
  });

  it("each pair of categorical colours differs by at least ΔE 10", () => {
    for (let i = 0; i < CATEGORICAL.length; i++) {
      for (let j = i + 1; j < CATEGORICAL.length; j++) {
        const d = deltaE(simulatedLab(CATEGORICAL[i]!), simulatedLab(CATEGORICAL[j]!));
        expect(d, `${CATEGORICAL[i]} and ${CATEGORICAL[j]}`).toBeGreaterThanOrEqual(10);
      }
    }
  });

  it("negative control: a red and a green pair fails the same ΔE 10 check", () => {
    const d = deltaE(simulatedLab("#d62728"), simulatedLab("#2ca02c"));
    expect(d).toBeLessThan(10);
  });
});
