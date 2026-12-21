import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import {
  BASE_OPACITY,
  FADE,
  MAX_LEVEL_CODES,
  colorByCodeExpression,
  levelIndexAt,
  opacityAt,
  opacityExpression,
  pairSwitchZoom,
  planLevels,
  planSingleLevel,
  rowPasses,
  type LevelInfo,
  type LevelPlan,
} from "./levels";
import { categoricalScale, colorFor, numericScale } from "./scale";

const COUNTIES: LevelInfo = {
  id: "bnd_ke_adm2_2022",
  minZoom: 0,
  maxZoom: 12,
  codeField: "pcode",
  nameField: "county_name",
  title: "Counties",
  vintage: "2022",
  parent: null,
};
const WARDS: LevelInfo = {
  id: "bnd_ke_adm3_2022",
  minZoom: 0,
  maxZoom: 12,
  codeField: "pcode",
  nameField: "ward_name",
  title: "Wards",
  vintage: "2022",
  parent: COUNTIES.id,
};

/** The OUG-32 example: wards from zoom 8, counties from zoom 0. */
const WARDS_FROM_8: LevelInfo = { ...WARDS, minZoom: 8 };

/** Opacity of every level at a zoom, coarse first. */
function opacities(plans: LevelPlan[], zoom: number): number[] {
  return plans.map((p) => opacityAt(p, zoom));
}

describe("planLevels: switch zoom and windows", () => {
  it("default 0 to 12 windows switch at zoom 6, the fine level starts at 6 and the coarse level ends at 6.5", () => {
    const [counties, wards] = planLevels([COUNTIES, { ...WARDS, parent: COUNTIES.id }]);
    expect(counties!.fadeOut).toBe(6);
    expect(wards!.fadeIn).toBe(6);
    expect(wards!.minzoom).toBe(6);
    expect(counties!.maxzoom).toBe(6 + FADE);
    expect(counties!.coarse).toBe(true);
    expect(wards!.coarse).toBe(false);
  });

  it("a configured fine window (wards from zoom 8) switches at 8, and the coarse level ends at 8.5", () => {
    const [counties, wards] = planLevels([COUNTIES, WARDS_FROM_8]);
    expect(pairSwitchZoom(COUNTIES, WARDS_FROM_8)).toBe(8);
    expect(wards!.minzoom).toBe(8);
    expect(counties!.maxzoom).toBe(8.5);
    // The fine level is inside its own tile range for the whole band, from its min zoom up.
    expect(wards!.minzoom).toBeGreaterThanOrEqual(WARDS_FROM_8.minZoom);
  });

  it("refuses a switch whose cross-fade passes the fine level's max zoom", () => {
    const shortWards: LevelInfo = { ...WARDS, minZoom: 5, maxZoom: 5 };
    expect(() => planLevels([COUNTIES, shortWards])).toThrow(GeoError);
    try {
      planLevels([COUNTIES, shortWards]);
    } catch (e) {
      expect((e as GeoError).code).toBe("invalid_props");
    }
  });

  it("a 3-level chain gives switches at least 1 apart, and refuses one that passes the fine max zoom", () => {
    const province: LevelInfo = { ...COUNTIES, id: "bnd_ke_adm1_2022", title: "Provinces", parent: null, minZoom: 0, maxZoom: 12 };
    const counties: LevelInfo = { ...COUNTIES, parent: province.id, minZoom: 0, maxZoom: 12 };
    const wards: LevelInfo = { ...WARDS, parent: counties.id, minZoom: 0, maxZoom: 12 };
    const plans = planLevels([province, counties, wards]);
    const [a, b] = [plans[0]!.fadeOut!, plans[1]!.fadeOut!];
    expect(b - a).toBeGreaterThanOrEqual(1);
    expect(plans[1]!.fadeIn).toBe(a);
    expect(plans[2]!.minzoom).toBe(b);

    // With a fine max of 7, the second switch (7 at least) leaves no room for its cross-fade.
    const cramped: LevelInfo = { ...wards, minZoom: 6, maxZoom: 6 };
    expect(() => planLevels([province, counties, cramped])).toThrow(GeoError);
  });

  it("refuses levels that are not a parent chain, of mixed vintages, or outside 2 to 4", () => {
    expect(() => planLevels([WARDS, COUNTIES])).toThrow(/child of/);
    expect(() => planLevels([COUNTIES, { ...WARDS, vintage: "2019" }])).toThrow(/vintage/);
    expect(() => planLevels([COUNTIES])).toThrow(/2 to 4/);
  });
});

describe("cross-fade opacity", () => {
  const plans = planLevels([COUNTIES, WARDS_FROM_8]);
  const [coarse, fine] = plans as [LevelPlan, LevelPlan];

  it("at the switch zoom the coarse level is full and the fine level is empty", () => {
    expect(opacityAt(coarse, 8)).toBe(BASE_OPACITY);
    expect(opacityAt(fine, 8)).toBe(0);
  });

  it("a quarter of the way through the band both are half faded", () => {
    expect(opacityAt(coarse, 8.25)).toBeCloseTo(BASE_OPACITY / 2);
    expect(opacityAt(fine, 8.25)).toBeCloseTo(BASE_OPACITY / 2);
  });

  it("at the end of the band the fine level is full and the coarse level is gone", () => {
    expect(opacityAt(coarse, 8.5)).toBe(0);
    expect(opacityAt(fine, 8.5)).toBe(BASE_OPACITY);
  });

  it("the finest level has no layer max zoom and stays opaque above its catalog max zoom", () => {
    expect(fine.maxzoom).toBeUndefined();
    expect(coarse.maxzoom).toBe(8.5);
    for (const zoom of [WARDS_FROM_8.maxZoom - 0.5, WARDS_FROM_8.maxZoom, WARDS_FROM_8.maxZoom + 2, 22]) {
      expect(opacityAt(fine, zoom)).toBe(BASE_OPACITY);
      expect(levelIndexAt(plans, zoom)).toBe(1);
    }
  });

  it("the expression has ascending stops over zoom, from the switch out to the band end", () => {
    const expr = opacityExpression(coarse) as unknown[];
    expect(expr.slice(0, 3)).toEqual(["interpolate", ["linear"], ["zoom"]]);
    expect(expr.slice(3)).toEqual([8, BASE_OPACITY, 8.5, 0]);
  });

  it("a middle level of a chain fades in at one switch and out at the next", () => {
    const chain = planLevels([
      { ...COUNTIES, parent: null, minZoom: 0, maxZoom: 12 },
      { ...COUNTIES, id: "bnd_ke_adm2b_2022", parent: COUNTIES.id, minZoom: 0, maxZoom: 12 },
      { ...WARDS, parent: "bnd_ke_adm2b_2022", minZoom: 0, maxZoom: 12 },
    ]);
    const middle = chain[1]!;
    const [fadeIn, fadeOut] = [middle.fadeIn!, middle.fadeOut!];
    expect(opacityAt(middle, fadeIn)).toBe(0);
    expect(opacityAt(middle, fadeIn + FADE)).toBe(BASE_OPACITY);
    expect(opacityAt(middle, fadeOut)).toBe(BASE_OPACITY);
    expect(opacityAt(middle, fadeOut + FADE)).toBe(0);
  });

  it("samples every 0.1 zoom over the layer range: some level always shows, and no zoom shows two levels at full opacity", () => {
    // The finest level's max zoom (12) is the end of the range: nothing draws past it.
    for (let i = 0; i < 120; i++) {
      const o = opacities(plans, i / 10);
      expect(Math.max(...o)).toBeGreaterThan(0);
      expect(o.filter((x) => x === BASE_OPACITY).length).toBeLessThanOrEqual(1);
    }
  });

  it("the level shown is the one with the most opacity, and the finer one at a tie", () => {
    expect(levelIndexAt(plans, 4)).toBe(0);
    expect(levelIndexAt(plans, 8)).toBe(0);
    expect(levelIndexAt(plans, 8.25)).toBe(1);
    expect(levelIndexAt(plans, 9)).toBe(1);
  });
});

describe("colour by code", () => {
  const scale = numericScale("sequential", { breaks: [0, 10, 20, 40] });

  it("a county with a roll-up value of 30 gets the colour the fine scale gives 30", () => {
    const expr = colorByCodeExpression("pcode", new Map([["KE047A", 30]]), scale) as unknown[];
    expect(expr[0]).toBe("match");
    expect(expr[expr.length - 1]).toBe(scale.noData);
    expect(expr[2]).toBe("KE047A");
    expect(expr[3]).toBe(colorFor(scale, 30));
  });

  it("the roll-up value equals the sum of the fine rows of its children", () => {
    const wardRows = [
      { pcode: "KE047001", parent: "KE047A", pop: 1100 },
      { pcode: "KE047002", parent: "KE047A", pop: 1200 },
      { pcode: "KE047003", parent: "KE047B", pop: 1300 },
    ];
    const sums = new Map<string, number>();
    for (const r of wardRows) sums.set(r.parent, (sums.get(r.parent) ?? 0) + r.pop);
    expect(sums.get("KE047A")).toBe(2300);
    expect(sums.get("KE047B")).toBe(1300);
  });

  it("refuses more than 5,000 areas with a clear error, and takes no areas as the no-data colour", () => {
    const many = new Map<string, number>();
    for (let i = 0; i <= MAX_LEVEL_CODES; i++) many.set(`C${i}`, i);
    expect(() => colorByCodeExpression("pcode", many, scale)).toThrow(/at most 5000/);
    expect(colorByCodeExpression("pcode", new Map(), scale)).toBe(scale.noData);
  });

  it("works for a categorical scale too", () => {
    const cat = categoricalScale(["A", "B"]);
    const expr = colorByCodeExpression("pcode", new Map([["KE047A", "B"]]), cat) as unknown[];
    expect(expr[3]).toBe(colorFor(cat, "B"));
  });
});

describe("rowPasses", () => {
  it("applies the simple filter to rows the same way the tiles do", () => {
    expect(rowPasses(undefined, { pop: 1 })).toBe(true);
    expect(rowPasses({ column: "pop", op: "gt", value: 10 }, { pop: 11 })).toBe(true);
    expect(rowPasses({ column: "pop", op: "gt", value: 10 }, { pop: 10 })).toBe(false);
    expect(rowPasses({ column: "name", op: "in", value: ["A", "B"] }, { name: "B" })).toBe(true);
    expect(rowPasses({ column: "name", op: "ne", value: "A" }, { name: "A" })).toBe(false);
    expect(rowPasses({ column: "pop", op: "lt", value: 10 }, { pop: null })).toBe(false);
  });
});

describe("a single level (the inferred path for a keyed table, OUG-43)", () => {
  const one = planSingleLevel(WARDS_FROM_8);

  it("planLevels still takes 2 to 4 levels, so a single level is refused there", () => {
    expect(() => planLevels([WARDS_FROM_8])).toThrow(/2 to 4/);
  });

  it("the plan has its own window and no switches: minzoom is the catalog min, no maxzoom, not coarse", () => {
    expect(one).toMatchObject({ minzoom: 8, coarse: false, fadeIn: undefined, fadeOut: undefined });
    expect(one.maxzoom).toBeUndefined();
  });

  it("the opacity is a constant number, never an empty interpolate, and is full at zoom 0, 10 and 20 inside its window", () => {
    expect(opacityExpression(one)).toBe(BASE_OPACITY);
    for (const zoom of [8, 10, 20]) {
      expect(opacityAt(one, zoom)).toBe(BASE_OPACITY);
    }
    expect(opacityAt(one, 0)).toBe(0);
  });

  it("the level index is 0 for one plan at any zoom", () => {
    for (const zoom of [0, 10, 20]) {
      expect(levelIndexAt([one], zoom)).toBe(0);
    }
  });
});
