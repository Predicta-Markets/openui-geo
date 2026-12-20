// UncertaintyLayer's pure helpers: relative widths, the default threshold, the hatch set, the fade
// opacity, the hatch image and the bundle. No network, no map.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import { pivotRanges, projectionRangeSql, type AreaRange } from "./projection-adapter";
import { quantile, defaultThreshold, fadeOpacity, hatchImage, hatchedKeys, relativeWidth, relativeWidths, buildUncertaintyBundle, HATCH_IMAGE_ID, HATCH_ALPHA, FADE_MAX_OPACITY } from "./uncertainty";
import type { TileJson } from "./tilejson";

const tilejson = JSON.parse(readFileSync(join(__dirname, "../../../../testdata/tilejson/wards_change.json"), "utf8")) as TileJson;
const geometry = { dataset: "ds_wards", key: "pcode", label: "ward_name" };

/** Nine narrow widths (0.02) and three wide ones (0.30), as in the range fixture. */
const NARROW = ["KE047001", "KE047003", "KE047004", "KE047005", "KE047006", "KE047008", "KE047009", "KE047010", "KE047012"];
const WIDE = ["KE047002", "KE047007", "KE047011"];

/** A range of relative width `width` around `value`. */
function range(value: number, width: number): AreaRange {
  return { value, low: value * (1 - width / 2), high: value * (1 + width / 2) };
}

/** The alpha of a `rgba(255, 255, 255, a)` fade colour. */
function alphaOf(color: string): number {
  return Number(/rgba\(255, 255, 255, ([\d.]+)\)/.exec(color)?.[1]);
}

function fixtureRanges(): Map<string, AreaRange> {
  const out = new Map<string, AreaRange>();
  NARROW.forEach((id, i) => out.set(id, range(100 + i * 10, 0.02)));
  WIDE.forEach((id, i) => out.set(id, range(200 + i * 10, 0.3)));
  return out;
}

describe("relative width", () => {
  it("is (high - low) divided by the value's size", () => {
    expect(relativeWidth({ value: 200, low: 180, high: 230 })).toBeCloseTo(0.25, 10);
  });

  it("is undefined when the value is 0, so that area is skipped", () => {
    expect(relativeWidth({ value: 0, low: -1, high: 1 })).toBeUndefined();
    expect(relativeWidths(new Map([["a", { value: 0, low: -1, high: 1 }]])).size).toBe(0);
  });
});

describe("the default threshold", () => {
  it("is the 75th percentile with linear interpolation, the numpy default", () => {
    expect(quantile([1, 2, 3, 4], 0.75)).toBeCloseTo(3.25, 10);
    expect(quantile([5], 0.75)).toBe(5);
  });

  it("falls between the narrow and wide groups of the range fixture (0.02 + 0.25 × 0.28)", () => {
    const widths = relativeWidths(fixtureRanges());
    expect(defaultThreshold(widths.values())).toBeCloseTo(0.02 + 0.25 * (0.3 - 0.02), 10);
  });

  it("is undefined when no area has a width", () => {
    expect(defaultThreshold([])).toBeUndefined();
  });
});

describe("the hatched set", () => {
  it("is the areas strictly wider than the threshold", () => {
    const widths = new Map([["a", 0.1], ["b", 0.2], ["c", 0.3]]);
    expect(hatchedKeys(widths, 0.2)).toEqual(["c"]);
    expect(hatchedKeys(widths, 0.1)).toEqual(["b", "c"]);
  });

  it("is empty when every width is equal: the threshold equals that width, so nothing is strictly wider", () => {
    const widths = new Map([["a", 0.25], ["b", 0.25], ["c", 0.25]]);
    const threshold = defaultThreshold(widths.values());
    expect(threshold).toBe(0.25);
    expect(hatchedKeys(widths, threshold!)).toEqual([]);
  });
});

describe("the fade opacity", () => {
  it("grows with the width, up to the cap for the widest area", () => {
    expect(fadeOpacity(0.3, 0.3)).toBeCloseTo(FADE_MAX_OPACITY, 10);
    expect(fadeOpacity(0.15, 0.3)).toBeCloseTo(FADE_MAX_OPACITY / 2, 10);
    expect(fadeOpacity(0.02, 0.3)).toBeLessThan(fadeOpacity(0.3, 0.3));
  });

  it("is 0 for a zero width or an unknown maximum", () => {
    expect(fadeOpacity(0, 0.3)).toBe(0);
    expect(fadeOpacity(0.1, 0)).toBe(0);
  });
});

describe("the hatch image", () => {
  it("is an 8 by 8 RGBA tile of 45-degree strokes in #1f2937 at the hatch alpha", () => {
    const img = hatchImage();
    expect(img.width).toBe(8);
    expect(img.height).toBe(8);
    expect(img.data.length).toBe(8 * 8 * 4);
    const set = new Set<string>();
    for (let y = 0; y < 8; y++) {
      for (let x = 0; x < 8; x++) {
        const i = (y * 8 + x) * 4;
        const px = [...img.data.slice(i, i + 4)];
        if (px[3] !== 0) {
          expect(px).toEqual([31, 41, 55, Math.round(HATCH_ALPHA * 255)]);
          set.add(`${x},${y}`);
        }
      }
    }
    // Strokes run along x + y constant, so the set is closed under the tile's diagonal shift.
    expect(set.size).toBe(16);
    expect(set.has("0,0")).toBe(true);
    expect(set.has("1,7")).toBe(true);
    expect(set.has("2,0")).toBe(false);
  });
});

describe("the bundle", () => {
  it("hatches exactly the wide areas of the fixture on the default threshold", () => {
    const b = buildUncertaintyBundle({ id: "unc", geometry, tilejson, ranges: fixtureRanges(), style: "hatch" });
    expect(b.layers.map((l) => l.id)).toEqual(["unc-hatch"]);
    expect(b.hatched.sort()).toEqual([...WIDE].sort());
    expect(b.layers[0]!.type === "fill" && b.layers[0]!.paint).toEqual({ "fill-pattern": HATCH_IMAGE_ID });
  });

  it("draws nothing when there are no ranges (an observed period)", () => {
    const b = buildUncertaintyBundle({ id: "unc", geometry, tilejson, ranges: new Map(), style: "hatch" });
    expect(b.layers).toEqual([]);
    expect(b.threshold).toBeUndefined();
  });

  it("fades each area in proportion to its width in the fade style", () => {
    const b = buildUncertaintyBundle({ id: "unc", geometry, tilejson, ranges: fixtureRanges(), style: "fade" });
    expect(b.layers.map((l) => l.id)).toEqual(["unc-fade"]);
    const paint = (b.layers[0] as { paint: Record<string, unknown> }).paint;
    expect(paint["fill-opacity"]).toBe(1);
    const list = paint["fill-color"] as unknown[];
    expect(list[0]).toBe("match");
    expect(alphaOf(list[list.indexOf(WIDE[0]!) + 1] as string)).toBeCloseTo(FADE_MAX_OPACITY, 4);
    expect(alphaOf(list[list.indexOf(NARROW[0]!) + 1] as string)).toBeCloseTo(fadeOpacity(0.02, 0.3), 4);
  });

  it("uses an explicit threshold instead of the default", () => {
    expect(buildUncertaintyBundle({ id: "u", geometry, tilejson, ranges: fixtureRanges(), style: "hatch", threshold: 0.1 }).hatched.sort()).toEqual([...WIDE].sort());
    expect(buildUncertaintyBundle({ id: "u", geometry, tilejson, ranges: fixtureRanges(), style: "hatch", threshold: 0.9 }).hatched).toEqual([]);
  });

  it("throws invalid_props when the boundary tiles lack the join column", () => {
    const bad = { ...tilejson, vector_layers: [{ id: "wards", fields: { ward_name: "String" } }] } as TileJson;
    expect(() => buildUncertaintyBundle({ id: "u", geometry, tilejson: bad, ranges: fixtureRanges(), style: "hatch" })).toThrow(GeoError);
  });
});

describe("the range query", () => {
  it("selects the named low and high columns for one period and scenario", () => {
    const sql = projectionRangeSql({ dataset: "proj_wards_2030", period: 2030, lowField: "lo", highField: "hi" });
    expect(sql).toBe(
      "SELECT feature_id, value, lo AS low, hi AS high, (lo IS NOT NULL) AS has_low, (hi IS NOT NULL) AS has_high FROM proj_wards_2030 WHERE scenario = 'baseline' AND period = '2030'",
    );
  });

  it("refuses a column name that is not a plain identifier", () => {
    expect(() => projectionRangeSql({ dataset: "proj_wards_2030", period: 2030, lowField: "low; DROP TABLE x" })).toThrow(GeoError);
  });

  it("skips rows with a null bound, so an observed period gives no ranges", () => {
    // The client decodes a null bound to 0, so the has_low / has_high flags are what mark it.
    const result = {
      columns: {
        feature_id: ["a", "b"],
        value: [10, 20],
        low: [0, 18],
        high: [0, 22],
        has_low: [false, true],
        has_high: [false, true],
      },
      numRows: 2,
    } as unknown as Parameters<typeof pivotRanges>[0];
    expect([...pivotRanges(result).keys()]).toEqual(["b"]);
  });
});
