import { describe, expect, it } from "vitest";
import { composite, contrastRatio, hexToRgb, relativeLuminance, textColorFor } from "./contrast";
import { DIVERGING_NEGATIVE_BY_COUNT, DIVERGING_POSITIVE_BY_COUNT, MAP_BACKGROUND, TEXT_DARK, TEXT_LIGHT } from "./palette";

/** Every colour a diverging scale can draw: the darkest blue to the darkest orange. */
const DIVERGING = [...DIVERGING_NEGATIVE_BY_COUNT[2], ...DIVERGING_POSITIVE_BY_COUNT[4]];

describe("contrastRatio", () => {
  it("is 21 for black on white, and 1 for a colour on itself", () => {
    expect(contrastRatio("#000000", "#ffffff")).toBeCloseTo(21, 5);
    expect(contrastRatio("#4b5563", "#4b5563")).toBeCloseTo(1, 5);
  });

  it("does not depend on the order of the colours", () => {
    expect(contrastRatio(TEXT_DARK, "#2f6fae")).toBe(contrastRatio("#2f6fae", TEXT_DARK));
  });

  it("reads hex colours and rejects anything else", () => {
    expect(hexToRgb("#2f6fae")).toEqual([47, 111, 174]);
    expect(() => hexToRgb("blue")).toThrow(RangeError);
    expect(relativeLuminance("#ffffff")).toBeCloseTo(1, 5);
  });
});

describe("composite", () => {
  it("is the fill at full opacity and the background at zero", () => {
    expect(composite("#2f6fae", 1)).toBe("#2f6fae");
    expect(composite("#2f6fae", 0)).toBe(MAP_BACKGROUND);
  });

  it("mixes the fill and the background at the given opacity", () => {
    // 0.8 * 47 + 0.2 * 255 = 88.6, 0.8 * 111 + 0.2 * 255 = 139.8, 0.8 * 174 + 0.2 * 255 = 190.2
    expect(composite("#2f6fae", 0.8)).toBe("#598cbe");
  });
});

describe("textColorFor", () => {
  it("picks dark text on every diverging fill at the map's fill opacity", () => {
    for (const fill of DIVERGING) expect(textColorFor(fill, 0.8)).toBe(TEXT_DARK);
  });

  it("never picks white text on a diverging fill at 0.8", () => {
    for (const fill of DIVERGING) expect(textColorFor(fill, 0.8)).not.toBe(TEXT_LIGHT);
  });

  it("picks whichever of the two colours has the higher ratio on the composite", () => {
    expect(textColorFor("#000000", 1)).toBe(TEXT_LIGHT);
    expect(textColorFor("#ffffff", 1)).toBe(TEXT_DARK);
  });
});

describe("label contrast on the diverging ramp", () => {
  // The fill is drawn at 0.8 (the card's ramp treatment) and at 0.5 (a LayerControl fade). Each is
  // measured on its composite over the map background, not on the raw fill.
  for (const opacity of [0.8, 0.5]) {
    it(`gives every diverging fill at ${opacity} opacity at least 4.5:1 with its label colour`, () => {
      for (const fill of DIVERGING) {
        const label = textColorFor(fill, opacity);
        const ratio = contrastRatio(label, composite(fill, opacity));
        expect(ratio, `${fill} at ${opacity}`).toBeGreaterThanOrEqual(4.5);
      }
    });
  }

  it("keeps the dark label on the darkest blue and the darkest orange above 4.9:1 at 0.8", () => {
    const blue = contrastRatio(TEXT_DARK, composite("#2f6fae", 0.8));
    const orange = contrastRatio(TEXT_DARK, composite("#b4501d", 0.8));
    expect(blue).toBeGreaterThan(4.9);
    expect(orange).toBeGreaterThan(4.9);
  });

  it("would fail white text on the darkest fills, which is why the labels are dark", () => {
    expect(contrastRatio(TEXT_LIGHT, composite("#2f6fae", 0.8))).toBeLessThan(4.5);
    expect(contrastRatio(TEXT_LIGHT, composite("#b4501d", 0.8))).toBeLessThan(4.5);
  });
});
