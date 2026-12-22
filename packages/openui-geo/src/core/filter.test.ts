import { validateStyleMin, type StyleSpecification } from "@maplibre/maplibre-gl-style-spec";
import { describe, expect, it } from "vitest";
import { filterExpression, highlightFilter, NO_MATCH, periodExpression, withPeriod } from "./filter";

/** Evaluates the few expression forms the period filter uses, the way MapLibre does for a feature. */
function matches(expr: unknown, props: Record<string, unknown>): boolean {
  const ev = (e: unknown): unknown => {
    if (!Array.isArray(e)) return e;
    const [op, ...args] = e as [string, ...unknown[]];
    if (op === "get") return props[args[0] as string];
    if (op === "to-string") {
      const v = ev(args[0]);
      return v === undefined || v === null ? "" : String(v);
    }
    if (op === "==") return ev(args[0]) === ev(args[1]);
    if (op === ">") return (ev(args[0]) as number) > (ev(args[1]) as number);
    if (op === "all") return args.every((a) => ev(a) === true);
    throw new Error(`unsupported op ${op}`);
  };
  return ev(expr) === true;
}

describe("filterExpression", () => {
  it.each([
    ["eq", "==", "KE001"],
    ["ne", "!=", "KE001"],
    ["lt", "<", 10],
    ["lte", "<=", 10],
    ["gt", ">", 10],
    ["gte", ">=", 10],
  ] as const)("maps %s to %s", (op, expected, value) => {
    expect(filterExpression({ column: "pop", op, value })).toEqual([expected, ["get", "pop"], value]);
  });

  it("uses a match over the list for in", () => {
    expect(filterExpression({ column: "pcode", op: "in", value: ["KE001", "KE002"] })).toEqual([
      "match",
      ["get", "pcode"],
      ["KE001", "KE002"],
      true,
      false,
    ]);
  });

  it("drops repeated list values so match labels stay unique", () => {
    expect(filterExpression({ column: "pcode", op: "in", value: ["a", "b", "a"] })).toEqual([
      "match",
      ["get", "pcode"],
      ["a", "b"],
      true,
      false,
    ]);
    expect(filterExpression({ column: "pop", op: "in", value: [1, 1] })).toEqual(["match", ["get", "pop"], [1], true, false]);
  });

  it("keeps a string that looks like an expression as a literal", () => {
    expect(filterExpression({ column: "pcode", op: "eq", value: "['get','x']" })).toEqual([
      "==",
      ["get", "pcode"],
      "['get','x']",
    ]);
  });

  it("produces no SQL: the output is an array expression with fixed operators only", () => {
    const out = JSON.stringify(filterExpression({ column: "pop", op: "gt", value: 1 }));
    expect(out).not.toMatch(/select|where|from|--|;/i);
  });

  it("refuses a list for a single-value op and a single value for in", () => {
    expect(() => filterExpression({ column: "pop", op: "eq", value: [1] })).toThrow(/one value/);
    expect(() => filterExpression({ column: "pcode", op: "in", value: "KE001" })).toThrow(/list/);
  });
});

describe("highlightFilter", () => {
  it("matches the hovered pcode, or nothing", () => {
    expect(highlightFilter("KE001")).toEqual(["==", ["get", "pcode"], "KE001"]);
    expect(highlightFilter(undefined)).toBe(NO_MATCH);
  });
});

describe("the highlight filters in a style", () => {
  const styleWith = (filter: unknown): StyleSpecification =>
    ({
      version: 8,
      sources: { a: { type: "vector", tiles: ["https://t.test/{z}/{x}/{y}"] } },
      layers: [{ id: "h", type: "line", source: "a", "source-layer": "data", filter }],
    }) as StyleSpecification;

  it("are valid MapLibre filters, so loading a map logs no style error", () => {
    expect(validateStyleMin(styleWith(NO_MATCH))).toEqual([]);
    expect(validateStyleMin(styleWith(highlightFilter("KE001")))).toEqual([]);
    expect(validateStyleMin(styleWith(withPeriod({ field: "period", value: "2020" }, NO_MATCH)))).toEqual([]);
  });
});

describe("periodExpression", () => {
  it("matches the canonical year whether the tile stores a number or a string", () => {
    const expr = periodExpression("period", "2019");
    expect(matches(expr, { period: 2019 })).toBe(true);
    expect(matches(expr, { period: "2019" })).toBe(true);
    expect(matches(expr, { period: 2020 })).toBe(false);
  });

  it("matches an ISO date stored as a string as it is", () => {
    const expr = periodExpression("period", "2019-01-01");
    expect(matches(expr, { period: "2019-01-01" })).toBe(true);
    expect(matches(expr, { period: "2019-02-01" })).toBe(false);
  });

  it("uses the field the period names, not a fixed column", () => {
    expect(periodExpression("year", "2019")).toEqual(["==", ["to-string", ["get", "year"]], "2019"]);
  });
});

describe("withPeriod", () => {
  const period = { field: "period", value: "2019" };
  const condition = [">", ["get", "pop"], 100];

  it("returns the filter unchanged when no period is set", () => {
    expect(withPeriod(undefined, condition)).toBe(condition);
    expect(withPeriod(undefined, undefined)).toBeUndefined();
  });

  it("returns the period alone when the model sets no filter", () => {
    expect(withPeriod(period, undefined)).toEqual(periodExpression("period", "2019"));
  });

  it("keeps the model's filter and requires both", () => {
    const expr = withPeriod(period, condition)!;
    expect(expr[0]).toBe("all");
    expect(matches(expr, { period: 2019, pop: 150 })).toBe(true);
    expect(matches(expr, { period: 2019, pop: 50 })).toBe(false);
    expect(matches(expr, { period: 2020, pop: 150 })).toBe(false);
  });
});
