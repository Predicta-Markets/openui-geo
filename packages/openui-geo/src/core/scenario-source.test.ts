import { describe, expect, it } from "vitest";
import { periodValue, scenarioFilter } from "./scenario-source";

describe("scenarioFilter", () => {
  it("is undefined when neither scenario nor period is set", () => {
    expect(scenarioFilter({})).toBeUndefined();
    expect(scenarioFilter({ scenario: null, period: null })).toBeUndefined();
  });

  it.each(["baseline", "low", "high", "wet_2050"])("filters on the named scenario %s", (name) => {
    expect(scenarioFilter({ scenario: name })).toEqual({
      expression: ["all", ["==", ["get", "scenario"], name]],
      columns: ["scenario"],
    });
  });

  it("compares a four-digit year as a number", () => {
    expect(scenarioFilter({ period: "2030" })).toEqual({
      expression: ["all", ["==", ["get", "period"], 2030]],
      columns: ["period"],
    });
  });

  it("compares an ISO date as a string", () => {
    expect(scenarioFilter({ period: "2030-06-01" })).toEqual({
      expression: ["all", ["==", ["get", "period"], "2030-06-01"]],
      columns: ["period"],
    });
  });

  it("combines scenario and period in one expression", () => {
    const f = scenarioFilter({ scenario: "high", period: "2030" });
    expect(f).toEqual({
      expression: ["all", ["==", ["get", "scenario"], "high"], ["==", ["get", "period"], 2030]],
      columns: ["scenario", "period"],
    });
  });

  it("rejects a period that is neither a year nor a date", () => {
    expect(() => periodValue("2030-6")).toThrow(TypeError);
    expect(() => scenarioFilter({ period: "last year" })).toThrow(/four-digit year/);
  });
});
