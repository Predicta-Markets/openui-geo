import { describe, expect, it } from "vitest";
import { filterExpression, highlightFilter, NO_MATCH } from "./filter";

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
