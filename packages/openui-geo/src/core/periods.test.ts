import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import { indexOfPeriod, parsePeriods, stepPeriods } from "./periods";

// Mirrors testdata/projection_sample.parquet: years 2019 to 2030, observed to 2024, projected after.
const SAMPLE_YEARS = Array.from({ length: 12 }, (_, i) => 2019 + i);
const sampleRows = SAMPLE_YEARS.map((year) => ({ period: String(year), is_projected: year > 2024 }));

describe("parsePeriods", () => {
  it("reads the year form from a list of period rows", () => {
    const set = parsePeriods({ periods: sampleRows });
    expect(set.kind).toBe("year");
    expect(set.periods).toHaveLength(12);
    expect(set.periods[0]).toEqual({ value: "2019", projected: false });
    expect(set.periods.at(-1)).toEqual({ value: "2030", projected: true });
    expect(set.lastObserved).toBe("2024");
  });

  it("accepts integer years and returns them as canonical strings", () => {
    const set = parsePeriods({ periods: [{ period: 2020, is_projected: false }, { period: 2021, is_projected: true }] });
    expect(set.periods.map((p) => p.value)).toEqual(["2020", "2021"]);
  });

  it("reads the date form, keeping the ISO date as the value", () => {
    const set = parsePeriods({
      periods: [
        { period: "2019-01-01", is_projected: false },
        { period: "2019-02-01", is_projected: false },
        { period: "2019-03-01", is_projected: true },
      ],
    });
    expect(set.kind).toBe("date");
    expect(set.periods.map((p) => p.value)).toEqual(["2019-01-01", "2019-02-01", "2019-03-01"]);
    expect(set.lastObserved).toBe("2019-02-01");
  });

  it("reads a plain list of periods with projected_from", () => {
    const set = parsePeriods({ periods: ["2023", "2024", "2025"], projected_from: "2025" });
    expect(set.periods.map((p) => p.projected)).toEqual([false, false, true]);
    expect(set.lastObserved).toBe("2024");
  });

  it("reads period_values when periods is absent", () => {
    const set = parsePeriods({ period_values: sampleRows.slice(0, 2) });
    expect(set.periods.map((p) => p.value)).toEqual(["2019", "2020"]);
  });

  it("sorts the periods and drops duplicates", () => {
    const set = parsePeriods({ periods: ["2021", "2019", "2021", "2020"], projected_from: "2030" });
    expect(set.periods.map((p) => p.value)).toEqual(["2019", "2020", "2021"]);
  });

  it("has no last observed period when every period is projected", () => {
    expect(parsePeriods({ periods: [{ period: "2030", is_projected: true }] }).lastObserved).toBeUndefined();
  });

  it("refuses years and dates mixed in one file, with a typed error", () => {
    const err = catchError(() => parsePeriods({ periods: [{ period: "2019" }, { period: "2020-01-01" }] }));
    expect(err).toBeInstanceOf(GeoError);
    expect(err).toMatchObject({ code: "invalid_response" });
    expect((err as GeoError).message).toMatch(/not both/);
  });

  it("refuses a brief with no periods list", () => {
    expect(() => parsePeriods({ id: "proj_x" })).toThrow(GeoError);
    expect(() => parsePeriods({ periods: [] })).toThrow(/no periods/);
  });

  it("refuses an unknown period shape with a typed error", () => {
    expect(() => parsePeriods({ periods: [{ year: 2019 }] })).toThrow(GeoError);
    expect(() => parsePeriods({ periods: ["Q1 2019"] })).toThrow(/four-digit year or an ISO date/);
    expect(() => parsePeriods({ periods: [{ period: "2019", is_projected: "no" }] })).toThrow(/is_projected/);
  });
});

describe("stepPeriods", () => {
  it("steps one period at a time for the year form, whatever the step", () => {
    const set = parsePeriods({ periods: sampleRows });
    expect(stepPeriods(set, "year")).toHaveLength(12);
    expect(stepPeriods(set, "month")).toHaveLength(12);
  });

  it("keeps every period for a date form stepped by month", () => {
    const set = parsePeriods({
      periods: ["2019-01-01", "2019-02-01", "2020-01-01"].map((p) => ({ period: p, is_projected: false })),
    });
    expect(stepPeriods(set, "month").map((p) => p.value)).toEqual(["2019-01-01", "2019-02-01", "2020-01-01"]);
  });

  it("keeps one period per year for a date form stepped by year", () => {
    const set = parsePeriods({
      periods: ["2019-01-01", "2019-02-01", "2020-01-01", "2020-02-01"].map((p) => ({ period: p, is_projected: false })),
    });
    expect(stepPeriods(set, "year").map((p) => p.value)).toEqual(["2019-01-01", "2020-01-01"]);
  });
});

describe("indexOfPeriod", () => {
  const periods = parsePeriods({ periods: sampleRows }).periods;
  it("finds a year by string or number, and returns -1 when absent", () => {
    expect(indexOfPeriod(periods, "2024")).toBe(5);
    expect(indexOfPeriod(periods, 2024)).toBe(5);
    expect(indexOfPeriod(periods, "2040")).toBe(-1);
    expect(indexOfPeriod(periods, undefined)).toBe(-1);
  });
});

function catchError(fn: () => unknown): unknown {
  try {
    fn();
  } catch (e) {
    return e;
  }
  return undefined;
}
