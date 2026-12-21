import { describe, expect, it } from "vitest";
import {
  composite,
  contrastRatio,
  hexToRgb,
  labelStyleFor,
  relativeLuminance,
  sequentialLabelColor,
  textColorFor,
} from "./contrast";
import {
  DIVERGING_NEGATIVE_BY_COUNT,
  DIVERGING_POSITIVE_BY_COUNT,
  MAP_BACKGROUND,
  SEQUENTIAL_BY_COUNT,
  TEXT_BLACK,
  TEXT_DARK,
  TEXT_LIGHT,
} from "./palette";
import { FADE_MAX_OPACITY, HATCH_ALPHA, HATCH_COLOR, HATCH_COVERAGE } from "./uncertainty";

/** Every colour a diverging scale can draw: the darkest blue to the darkest orange. */
const DIVERGING = [...DIVERGING_NEGATIVE_BY_COUNT[2], ...DIVERGING_POSITIVE_BY_COUNT[4]];

/** Every colour a sequential scale can draw: the lightest blue to the darkest blue, for 2 to 5 classes. */
const SEQUENTIAL = [...new Set(Object.values(SEQUENTIAL_BY_COUNT).flat())];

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

describe("labelStyleFor", () => {
  it("gives the darkest blue at 0.8 a solid chip, because neither label colour passes on it", () => {
    const style = labelStyleFor("#1d5c96", 0.8);
    expect(style.color).toBe(TEXT_LIGHT);
    expect(style.chip).toBe(TEXT_DARK);
    expect(contrastRatio(style.color, style.chip!)).toBeGreaterThanOrEqual(4.5);
  });

  it("gives the darkest blue at 0.5 plain dark text, with no chip", () => {
    expect(labelStyleFor("#1d5c96", 0.5)).toEqual({ color: TEXT_DARK, chip: null });
  });

  it("gives diverging fills no chip at 0.8 or 0.5", () => {
    for (const opacity of [0.8, 0.5]) {
      for (const fill of DIVERGING) expect(labelStyleFor(fill, opacity).chip, `${fill} at ${opacity}`).toBeNull();
    }
  });

  it("always returns the colour textColorFor gives", () => {
    for (const fill of DIVERGING) expect(labelStyleFor(fill, 0.8).color).toBe(textColorFor(fill, 0.8));
  });
});

describe("labelStyleFor on the sequential ramp", () => {
  // Chip only where the plain colour fails: the helper must not hand out chips it does not need,
  // and must give one wherever it does. Checked on every table entry at both opacities.
  for (const opacity of [0.8, 0.5]) {
    it(`reaches 4.5:1 on every sequential fill at ${opacity} opacity, with or without a chip`, () => {
      for (const table of Object.values(SEQUENTIAL_BY_COUNT)) {
        for (const fill of table) {
          const seen = composite(fill, opacity);
          const style = labelStyleFor(fill, opacity);
          const ratio = style.chip
            ? contrastRatio(style.color, style.chip)
            : contrastRatio(style.color, seen);
          expect(ratio, `${fill} at ${opacity}`).toBeGreaterThanOrEqual(4.5);
          expect(style.chip === null, `${fill} at ${opacity}: chip only where the plain colour fails`).toBe(
            contrastRatio(style.color, seen) >= 4.5,
          );
        }
      }
    });
  }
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

describe("label contrast under the uncertainty hatch", () => {
  // The hatch is drawn over ChangeLayer's fill and under its labels (GeoMap keeps marked labels on top),
  // so the label is read against the hatched fill. A stroke covers HATCH_COVERAGE of the tile, so the
  // eye sees the tile's average colour: that is what is measured here. The label colour is ChangeLayer's
  // (textColorFor at its fill opacity, 0.8). The halo, drawn over the strokes too, only adds to this.
  const CHANGE_FILL_OPACITY = 0.8;
  for (const fill of DIVERGING) {
    it(`keeps the label on ${fill} at least 4.5:1 under the hatch's tile average`, () => {
      const label = textColorFor(fill, CHANGE_FILL_OPACITY);
      const average = composite(HATCH_COLOR, HATCH_ALPHA * HATCH_COVERAGE, composite(fill, CHANGE_FILL_OPACITY));
      expect(contrastRatio(label, average)).toBeGreaterThanOrEqual(4.5);
    });
  }

  it("shows why the hatch alpha is below the mockup's 0.5: at 0.5 the darkest blue falls below 4.5:1", () => {
    const darkest = "#2f6fae";
    const base = composite(darkest, CHANGE_FILL_OPACITY);
    const atMockup = composite(HATCH_COLOR, 0.5 * HATCH_COVERAGE, base);
    expect(contrastRatio(textColorFor(darkest, CHANGE_FILL_OPACITY), atMockup)).toBeLessThan(4.5);
  });
});

describe("label contrast over the uncertainty fade", () => {
  // The fade is a white fill drawn over ChangeLayer's fill, at most FADE_MAX_OPACITY on the widest area.
  // GeoMap keeps ChangeLayer's labels above it, so only the fill behind the label is lightened.
  const CHANGE_FILL_OPACITY = 0.8;
  for (const fill of DIVERGING) {
    it(`keeps the label on ${fill} at least 4.5:1 at the strongest fade`, () => {
      const label = textColorFor(fill, CHANGE_FILL_OPACITY);
      const faded = composite("#ffffff", FADE_MAX_OPACITY, composite(fill, CHANGE_FILL_OPACITY));
      expect(contrastRatio(label, faded)).toBeGreaterThanOrEqual(4.5);
    });
  }

  it("shows why the labels must sit above the fade: drawn under it, the darkest orange's label falls below 4.5:1", () => {
    const darkest = "#b4501d";
    const label = textColorFor(darkest, CHANGE_FILL_OPACITY);
    const glyph = composite("#ffffff", FADE_MAX_OPACITY, label);
    const faded = composite("#ffffff", FADE_MAX_OPACITY, composite(darkest, CHANGE_FILL_OPACITY));
    expect(contrastRatio(glyph, faded)).toBeLessThan(4.5);
  });
});

describe("label contrast on the sequential ramp", () => {
  // The sequential fills are drawn at 1, at the card's 0.8 and at 0.5 (a LayerControl fade). Each is
  // measured on its composite over the map background. sequentialLabelColor must pass at every one.
  for (const opacity of [1, 0.8, 0.5]) {
    it(`gives every sequential fill at ${opacity} opacity at least 4.5:1 with its label colour`, () => {
      for (const fill of SEQUENTIAL) {
        const label = sequentialLabelColor(fill, opacity);
        const ratio = contrastRatio(label, composite(fill, opacity));
        expect(ratio, `${fill} at ${opacity}`).toBeGreaterThanOrEqual(4.5);
      }
    });
  }

  it("shows the darkest blue at 0.8 fails 4.5:1 with both textColorFor colours", () => {
    const seen = composite("#1d5c96", 0.8);
    expect(contrastRatio(TEXT_DARK, seen)).toBeLessThan(4.5);
    expect(contrastRatio(TEXT_LIGHT, seen)).toBeLessThan(4.5);
  });

  it("gives the darkest blue at 0.8 a passing label that is the black last resort", () => {
    const label = sequentialLabelColor("#1d5c96", 0.8);
    expect(label).toBe(TEXT_BLACK);
    expect(contrastRatio(label, composite("#1d5c96", 0.8))).toBeGreaterThanOrEqual(4.5);
  });

  it("returns the textColorFor colour where that already passes", () => {
    // The lightest blue at 1 is light enough that dark text passes, so the helper keeps textColorFor's choice.
    expect(sequentialLabelColor("#eff6fc", 1)).toBe(textColorFor("#eff6fc", 1));
    expect(sequentialLabelColor("#1d5c96", 1)).toBe(textColorFor("#1d5c96", 1));
  });
});
