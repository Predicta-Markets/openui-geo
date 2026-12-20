import { describe, expect, it } from "vitest";
import { isProjectedFor, latestPeriod, OBSERVED_LINE_PAINT, PROJECTED_LINE_PAINT, projectedLabel, type PeriodFlag } from "./projected";
import { PROJECTED_OUTLINE, OBSERVED_OUTLINE } from "./palette";

/** Observed 2019 to 2024, projected 2025 to 2030 (the shape of testdata/projection_sample.parquet). */
const flags: PeriodFlag[] = [
  ...[2019, 2020, 2021, 2022, 2023, 2024].map((period) => ({ period, is_projected: false })),
  ...[2025, 2026, 2027, 2028, 2029, 2030].map((period) => ({ period, is_projected: true })),
];

describe("isProjectedFor", () => {
  it("reads is_projected for the period shown", () => {
    expect(isProjectedFor(flags, 2030, false)).toBe(true);
    expect(isProjectedFor(flags, 2024, true)).toBe(false);
    expect(isProjectedFor(flags, 2025, false)).toBe(true);
  });

  it("uses the latest period when none is shown", () => {
    expect(latestPeriod(flags)).toBe(2030);
    expect(isProjectedFor(flags, undefined, false)).toBe(true);
  });

  it("is not projected for a period missing from the flags", () => {
    expect(isProjectedFor(flags, 2018, true)).toBe(false);
  });

  it("falls back to the kind rule while the flags are unknown", () => {
    expect(isProjectedFor(undefined, 2030, true)).toBe(true);
    expect(isProjectedFor(undefined, 2030, false)).toBe(false);
    expect(isProjectedFor(undefined, undefined, true)).toBe(true);
  });

  it("is never projected when the flags are known and empty", () => {
    expect(isProjectedFor([], undefined, true)).toBe(false);
    expect(latestPeriod([])).toBeUndefined();
  });
});

describe("projected look", () => {
  it("draws projected areas dashed and observed areas solid, in the palette colours", () => {
    expect(PROJECTED_LINE_PAINT).toEqual({ "line-color": PROJECTED_OUTLINE, "line-width": 1, "line-dasharray": [2, 2] });
    expect(OBSERVED_LINE_PAINT).toEqual({ "line-color": OBSERVED_OUTLINE, "line-width": 0.75 });
    expect(OBSERVED_LINE_PAINT).not.toHaveProperty("line-dasharray");
  });

  it("adds the word projected only to projected values", () => {
    expect(projectedLabel("+41%", true)).toBe("+41%, projected");
    expect(projectedLabel("+41%", false)).toBe("+41%");
  });
});
