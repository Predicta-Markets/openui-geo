import { describe, expect, it } from "vitest";
import {
  breakLabels,
  categoricalScale,
  colorExpression,
  colorFor,
  equalIntervalBreaks,
  formatValue,
  numericScale,
} from "./scale";
import { CATEGORICAL, DIVERGING_NEGATIVE_BY_COUNT, DIVERGING_POSITIVE_BY_COUNT, NO_DATA, SEQUENTIAL_BY_COUNT } from "./palette";

describe("equalIntervalBreaks", () => {
  it("cuts equal widths between min and max, both ends included", () => {
    expect(equalIntervalBreaks({ count: 4, min: 0, max: 100 }, "sequential")).toEqual([0, 25, 50, 75, 100]);
  });

  it("puts exactly 0 at the middle of a diverging scale", () => {
    expect(equalIntervalBreaks({ count: 4, min: -30, max: 30 }, "diverging")).toEqual([-30, -15, 0, 15, 30]);
  });

  it("enforces the class caps and the diverging symmetry", () => {
    expect(() => equalIntervalBreaks({ count: 6, min: 0, max: 6 }, "sequential")).toThrow(/2 to 5 classes/);
    expect(() => equalIntervalBreaks({ count: 4, min: -20, max: 30 }, "diverging")).toThrow(/min = -max/);
    expect(() => equalIntervalBreaks({ count: 3, min: -30, max: 30 }, "diverging")).toThrow(/2 or 4/);
  });

  it("rejects zero-width classes", () => {
    expect(() => equalIntervalBreaks({ count: 2, min: 5, max: 5 }, "sequential")).toThrow(/min below max/);
  });
});

describe("numericScale", () => {
  it("has one colour per class, from the sequential table for that count", () => {
    const s = numericScale("sequential", { breaks: [0, 500, 1000, 1500] });
    expect(s.colors).toEqual([...SEQUENTIAL_BY_COUNT[3]]);
    expect(s.breaks).toEqual([0, 500, 1000, 1500]);
    expect(s.noData).toBe(NO_DATA);
  });

  it("uses exactly one of breaks or classes", () => {
    expect(() => numericScale("sequential", {})).toThrow(/exactly one/);
    expect(() => numericScale("sequential", { breaks: [0, 1, 2], classes: { count: 2, min: 0, max: 4 } })).toThrow(/exactly one/);
  });

  it("caps a sequential scale at 2 to 5 classes", () => {
    expect(() => numericScale("sequential", { breaks: [0, 1] })).toThrow(/2 to 5 classes/);
    expect(() => numericScale("sequential", { breaks: [0, 1, 2, 3, 4, 5, 6] })).toThrow(/2 to 5 classes/);
  });

  it("requires breaks to ascend strictly", () => {
    expect(() => numericScale("sequential", { breaks: [0, 1, 1, 2] })).toThrow(/ascending/);
  });

  it("gives the classes below 0 and above 0 their own colours, with 0 as a boundary", () => {
    const s = numericScale("diverging", { breaks: [-5, 0, 10, 20, 30] });
    expect(s.colors).toEqual([...DIVERGING_NEGATIVE_BY_COUNT[1], ...DIVERGING_POSITIVE_BY_COUNT[3]]);
    expect(s.colors).toEqual(["#dbe8f5", "#f8dcc0", "#f2b483", "#b4501d"]);
  });

  it("builds the darkest blue at the lowest class when there are two below 0", () => {
    const s = numericScale("diverging", { breaks: [-10, -5, 0, 10] });
    expect(s.colors).toEqual(["#2f6fae", "#dbe8f5", "#f8dcc0"]);
  });

  it("requires 0 among the breaks of a diverging scale, and caps each side", () => {
    expect(() => numericScale("diverging", { breaks: [-10, 5] })).toThrow(/0 among its breaks/);
    expect(() => numericScale("diverging", { breaks: [-15, -10, -5, 0, 10] })).toThrow(/1 or 2 classes below 0/);
    expect(() => numericScale("diverging", { breaks: [0, 10, 20, 30, 40, 50, 60] })).toThrow(/1 or 2 classes below 0/);
  });

  it("builds a diverging scale from classes centred on 0", () => {
    const s = numericScale("diverging", { classes: { count: 4, min: -20, max: 20 } });
    expect(s.breaks).toEqual([-20, -10, 0, 10, 20]);
    expect(s.colors).toHaveLength(4);
  });
});

describe("categoricalScale", () => {
  it("assigns palette colours in category order", () => {
    const s = categoricalScale(["Farmland", "Water"]);
    expect(s.colors).toEqual([CATEGORICAL[0], CATEGORICAL[1]]);
  });

  it("holds 1 to 4 unique categories of one type", () => {
    expect(() => categoricalScale([])).toThrow(/1 to 4/);
    expect(() => categoricalScale(["a", "b", "c", "d", "e"])).toThrow(/1 to 4/);
    expect(() => categoricalScale(["a", "a"])).toThrow(/unique/);
    expect(() => categoricalScale(["a", 1])).toThrow(/all be text or all numbers/);
    expect(categoricalScale([1, 2, 3]).categories).toEqual([1, 2, 3]);
  });
});

describe("formatValue", () => {
  const diverging = { kind: "diverging" as const };
  const sequential = { kind: "sequential" as const };

  it("labels a diverging scale with a real minus, a bare zero and a plus", () => {
    expect(formatValue(-20, diverging, "%")).toBe("−20%");
    expect(formatValue(-5, diverging)).toBe("−5");
    expect(formatValue(0, diverging)).toBe("0");
    expect(formatValue(15, diverging)).toBe("+15");
    expect(formatValue(30, diverging, "%")).toBe("+30%");
  });

  it("labels a sequential scale without signs", () => {
    expect(formatValue(1000, sequential)).toBe("1,000");
    expect(formatValue(400, sequential)).toBe("400");
  });

  it("puts a word unit after a space", () => {
    expect(formatValue(12, sequential, "mm")).toBe("12 mm");
  });

  it("refuses non-finite values", () => {
    expect(() => formatValue(Number.NaN, sequential)).toThrow(/finite/);
  });

  it("labels the mockup's diverging breaks: units on the first and last only", () => {
    // Acceptance criterion 2: −5%, 0, +10, +20, +30%.
    const s = numericScale("diverging", { breaks: [-5, 0, 10, 20, 30] });
    expect(breakLabels(s, "%")).toEqual(["−5%", "0", "+10", "+20", "+30%"]);
  });
});

describe("colorFor", () => {
  const s = numericScale("sequential", { breaks: [0, 10, 20] });

  it("clamps values outside the outer boundaries to the outer classes", () => {
    expect(colorFor(s, -100)).toBe(s.colors[0]);
    expect(colorFor(s, 500)).toBe(s.colors[1]);
  });

  it("puts a value on a boundary into the class above it", () => {
    expect(colorFor(s, 0)).toBe(s.colors[0]);
    expect(colorFor(s, 10)).toBe(s.colors[1]);
    expect(colorFor(s, 9.99)).toBe(s.colors[0]);
  });

  it("uses no-data for missing or non-numeric values", () => {
    expect(colorFor(s, undefined)).toBe(NO_DATA);
    expect(colorFor(s, "12")).toBe(NO_DATA);
    expect(colorFor(s, Number.NaN)).toBe(NO_DATA);
  });

  it("matches categories by value, and falls back to no-data", () => {
    const c = categoricalScale(["Farmland", "Water"]);
    expect(colorFor(c, "Water")).toBe(CATEGORICAL[1]);
    expect(colorFor(c, "Roads")).toBe(NO_DATA);
  });
});

describe("colorExpression", () => {
  it("is a step over the inner boundaries, guarded for missing values, with palette colours only", () => {
    const s = numericScale("sequential", { breaks: [0, 10, 20] });
    const expr = colorExpression("change_pct", s);
    expect(expr[0]).toBe("case");
    expect(expr[3]).toBe(NO_DATA);
    expect(expr[2]).toEqual(["step", ["get", "change_pct"], s.colors[0], 10, s.colors[1]]);
  });

  it("is a match over the categories, with numbers allowed as labels", () => {
    expect(colorExpression("landuse", categoricalScale(["Farmland", "Water"]))).toEqual([
      "match",
      ["get", "landuse"],
      "Farmland",
      CATEGORICAL[0],
      "Water",
      CATEGORICAL[1],
      NO_DATA,
    ]);
    expect(colorExpression("zone", categoricalScale([1, 2]))).toEqual(["match", ["get", "zone"], 1, CATEGORICAL[0], 2, CATEGORICAL[1], NO_DATA]);
  });

  it("builds the largest allowed scale of each kind", () => {
    const seq = numericScale("sequential", { breaks: [0, 1, 2, 3, 4, 5] });
    expect(seq.colors).toHaveLength(5);
    const div = numericScale("diverging", { breaks: [-20, -10, 0, 10, 20, 30, 40] });
    expect(div.colors).toHaveLength(6);
    expect(new Set(div.colors).size).toBe(6);
    expect(categoricalScale(["a", "b", "c", "d"]).colors).toHaveLength(4);
  });
});
