import { describe, expect, it } from "vitest";
import { breakLabels, categoricalScale, colorExpression, equalIntervalBreaks, formatValue, numericScale } from "./scale";
import { CATEGORICAL, NO_DATA, SEQUENTIAL } from "./palette";

describe("equalIntervalBreaks", () => {
  it("cuts equal widths between min and max", () => {
    expect(equalIntervalBreaks({ count: 4, min: 0, max: 100 }, "sequential")).toEqual([25, 50, 75]);
  });

  it("puts exactly 0 at the middle of a diverging scale", () => {
    expect(equalIntervalBreaks({ count: 4, min: -30, max: 30 }, "diverging")).toEqual([-15, 0, 15]);
  });

  it("rejects a diverging scale that is not symmetric or has an odd count", () => {
    expect(() => equalIntervalBreaks({ count: 4, min: -20, max: 30 }, "diverging")).toThrow(/min = -max/);
    expect(() => equalIntervalBreaks({ count: 3, min: -30, max: 30 }, "diverging")).toThrow(/even count/);
  });

  it("rejects zero-width classes", () => {
    expect(() => equalIntervalBreaks({ count: 2, min: 5, max: 5 }, "sequential")).toThrow(/min < max/);
  });
});

describe("numericScale", () => {
  it("has one colour per class, from the sequential ramp", () => {
    const s = numericScale("sequential", { breaks: [400, 700, 1000, 1300] });
    expect(s.colors).toHaveLength(5);
    expect(s.colors[0]).toBe(SEQUENTIAL[0]);
    expect(s.colors[4]).toBe(SEQUENTIAL[4]);
    expect(s.noData).toBe(NO_DATA);
  });

  it("uses exactly one of breaks or classes", () => {
    expect(() => numericScale("sequential", {})).toThrow(/exactly one/);
    expect(() => numericScale("sequential", { breaks: [1, 2], classes: { count: 2, min: 0, max: 4 } })).toThrow(/exactly one/);
  });

  it("requires breaks to ascend strictly", () => {
    expect(() => numericScale("sequential", { breaks: [1, 1, 2] })).toThrow(/ascending/);
  });

  it("gives the negative and positive classes separate colours around 0", () => {
    const s = numericScale("diverging", { breaks: [-10, 0, 10] });
    expect(s.colors).toHaveLength(4);
    expect(s.colors[0]).toBe("#2f6fae");
    expect(s.colors[3]).toBe("#b4501d");
    expect(s.colors[1]).not.toBe(s.colors[2]);
  });

  it("requires 0 among the breaks of a diverging scale", () => {
    expect(() => numericScale("diverging", { breaks: [-10, 5] })).toThrow(/0 as a class boundary/);
  });

  it("builds a diverging scale from classes centred on 0", () => {
    const s = numericScale("diverging", { classes: { count: 4, min: -20, max: 20 } });
    expect(s.breaks).toEqual([-10, 0, 10]);
  });
});

describe("categoricalScale", () => {
  it("assigns palette colours in order", () => {
    const s = categoricalScale(["Farmland", "Residential"]);
    expect(s.colors).toEqual([CATEGORICAL[0], CATEGORICAL[1]]);
  });

  it("holds 1 to 4 unique categories", () => {
    expect(() => categoricalScale([])).toThrow(/1 to 4/);
    expect(() => categoricalScale(["a", "b", "c", "d", "e"])).toThrow(/1 to 4/);
    expect(() => categoricalScale(["a", "a"])).toThrow(/unique/);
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

  it("labels each break for a legend", () => {
    expect(breakLabels(numericScale("diverging", { breaks: [-5, 0, 15] }), "%")).toEqual(["−5%", "0%", "+15%"]);
  });
});

describe("colorExpression", () => {
  it("is a step over the breaks, guarded for missing values, with palette colours only", () => {
    const s = numericScale("sequential", { breaks: [10, 20] });
    const expr = colorExpression("change_pct", s);
    expect(expr[0]).toBe("case");
    expect(expr[3]).toBe(NO_DATA);
    expect(JSON.stringify(expr)).toContain('"step"');
    expect(expr[2]).toEqual(["step", ["get", "change_pct"], s.colors[0], 10, s.colors[1], 20, s.colors[2]]);
  });

  it("is a match over the categories", () => {
    const s = categoricalScale(["Farmland", "Water"]);
    expect(colorExpression("landuse", s)).toEqual([
      "match",
      ["get", "landuse"],
      "Farmland",
      CATEGORICAL[0],
      "Water",
      CATEGORICAL[1],
      NO_DATA,
    ]);
  });
});
