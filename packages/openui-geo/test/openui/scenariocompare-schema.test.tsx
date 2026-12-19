import { describe, expect, it } from "vitest";
import { geoComponents } from "../../src/openui";
import { geoChildren } from "../../src/openui/children";
import { ScenarioCompare, scenarioCompareProps } from "../../src/openui/ScenarioCompare";
import { ScenarioControl, scenarioControlProps } from "../../src/openui/ScenarioControl";

const side = (over: Record<string, unknown> = {}) => ({ dataset: "proj_population", scenario: "low", ...over });
const base = {
  left: side(),
  right: side({ scenario: "high" }),
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};

describe("ScenarioCompare schema", () => {
  it("accepts the same dataset differing in scenario, in period, or in both", () => {
    expect(scenarioCompareProps.safeParse(base).success).toBe(true);
    expect(
      scenarioCompareProps.safeParse({ ...base, left: side({ scenario: undefined, period: "2024" }), right: side({ scenario: undefined, period: "2030" }) }).success,
    ).toBe(true);
    expect(scenarioCompareProps.safeParse({ ...base, right: side({ period: "2030-06-01" }) }).success).toBe(true);
  });

  it("accepts two different datasets, with or without a scenario or period", () => {
    expect(scenarioCompareProps.safeParse({ ...base, right: { dataset: "proj_other" } }).success).toBe(true);
    expect(scenarioCompareProps.safeParse({ ...base, left: { dataset: "ds_wards" }, right: { dataset: "proj_other", scenario: "high" } }).success).toBe(true);
  });

  it("rejects identical sides, with the same dataset, scenario and period", () => {
    const r = scenarioCompareProps.safeParse({ ...base, right: side({ scenario: "low" }) });
    expect(r.success).toBe(false);
    expect(r.success ? "" : r.error.issues.map((i) => i.message).join(" ")).toMatch(/same view/);
    expect(scenarioCompareProps.safeParse({ ...base, left: { dataset: "ds_wards" }, right: { dataset: "ds_wards" } }).success).toBe(false);
  });

  it("rejects coordinates and number arrays where a dataset is expected", () => {
    expect(scenarioCompareProps.safeParse({ ...base, left: { dataset: [36.8, -1.3] } }).success).toBe(false);
    expect(scenarioCompareProps.safeParse({ ...base, right: { dataset: "[36.8, -1.3]" } }).success).toBe(false);
    expect(scenarioCompareProps.safeParse({ ...base, right: { dataset: "wards" } }).success).toBe(false);
  });

  it("rejects a period that is neither a year nor an ISO date", () => {
    expect(scenarioCompareProps.safeParse({ ...base, right: side({ period: "2030-6" }) }).success).toBe(false);
    expect(scenarioCompareProps.safeParse({ ...base, right: side({ period: 2030 }) }).success).toBe(false);
  });

  it("keeps the scale rules of VectorLayer: 0 among diverging breaks, one of breaks or classes", () => {
    expect(scenarioCompareProps.safeParse({ ...base, breaks: [-5, 2, 10] }).success).toBe(false);
    expect(scenarioCompareProps.safeParse({ ...base, breaks: undefined, classes: { count: 2, min: -4, max: 4 } }).success).toBe(true);
    expect(scenarioCompareProps.safeParse({ ...base, classes: { count: 2, min: -4, max: 4 } }).success).toBe(false);
    expect(scenarioCompareProps.safeParse({ ...base, breaks: undefined }).success).toBe(false);
    expect(
      scenarioCompareProps.safeParse({ ...base, scale: "categorical", breaks: undefined, categories: ["a", "b"] }).success,
    ).toBe(true);
  });

  it("accepts null for the optional slots and rejects an unknown key", () => {
    expect(
      scenarioCompareProps.safeParse({ ...base, mode: null, center: null, zoom: null, label: null, labels: null, basemap: null, classes: null }).success,
    ).toBe(true);
    expect(scenarioCompareProps.safeParse({ ...base, colour: "red" }).success).toBe(false);
    expect(scenarioCompareProps.safeParse({ ...base, mode: "stack" }).success).toBe(false);
  });

  it("is a top-level component, in geoComponents and not a GeoMap child", () => {
    expect(geoComponents).toContain(ScenarioCompare);
    expect(geoChildren().some((c) => c.component.name === "ScenarioCompare")).toBe(false);
  });
});

describe("ScenarioControl schema", () => {
  it("accepts no props and a named default", () => {
    expect(scenarioControlProps.safeParse({}).success).toBe(true);
    expect(scenarioControlProps.safeParse({ defaultValue: "high" }).success).toBe(true);
    expect(scenarioControlProps.safeParse({ defaultValue: null }).success).toBe(true);
  });

  it("rejects a value that is not a scenario name, and an unknown key", () => {
    expect(scenarioControlProps.safeParse({ defaultValue: "High Case" }).success).toBe(false);
    expect(scenarioControlProps.safeParse({ defaultValue: 2030 }).success).toBe(false);
    expect(scenarioControlProps.safeParse({ period: "2030" }).success).toBe(false);
  });

  it("is a control: registered as one, in geoComponents, not counted as a layer", () => {
    expect(geoComponents).toContain(ScenarioControl);
    expect(geoChildren().find((c) => c.component.name === "ScenarioControl")?.kind).toBe("control");
  });
});
