import { describe, expect, it, vi } from "vitest";
import type { QueryResult } from "./api-types";
import type { GeoClient } from "./client";
import { GeoError } from "./errors";
import {
  geometryRefOf,
  periodFlags,
  pivotAreas,
  projectionAreasSql,
  projectionPeriodsSql,
  readProjectionAreas,
  readProjectionPeriods,
} from "./projection-adapter";

const columns = (cols: Record<string, unknown[]>): QueryResult => ({
  columns: cols as Record<string, ArrayLike<unknown>>,
  numRows: Object.values(cols)[0]!.length,
});

describe("projectionPeriodsSql", () => {
  it("selects one row per period for the scenario, baseline by default", () => {
    expect(projectionPeriodsSql("proj_wards_2030")).toBe(
      "SELECT period, is_projected FROM proj_wards_2030 WHERE scenario = 'baseline' GROUP BY period, is_projected ORDER BY period",
    );
  });

  it("doubles quotes in the scenario so it cannot end the string", () => {
    const sql = projectionPeriodsSql("proj_wards_2030", "o'brien");
    expect(sql).toContain("WHERE scenario = 'o''brien'");
  });

  it("rejects an ID that is not a projection, before any SQL is built", () => {
    expect(() => projectionPeriodsSql("ds_wards")).toThrow(GeoError);
    expect(() => projectionPeriodsSql("proj_Wards; DROP TABLE x")).toThrow(GeoError);
    expect(() => projectionPeriodsSql("wards")).toThrow(/is not a projection ID/);
  });

  it("rejects an empty or over-long scenario", () => {
    expect(() => projectionPeriodsSql("proj_wards_2030", "")).toThrow(GeoError);
    expect(() => projectionPeriodsSql("proj_wards_2030", "x".repeat(65))).toThrow(GeoError);
    expect(() => projectionPeriodsSql("proj_wards_2030", "x".repeat(64))).not.toThrow();
  });
});

describe("projectionAreasSql", () => {
  it("selects the two periods for every area of the scenario", () => {
    expect(projectionAreasSql({ dataset: "proj_wards_2030", periods: [2024, 2030] })).toBe(
      "SELECT feature_id, period, value, is_projected FROM proj_wards_2030 WHERE scenario = 'baseline' AND period IN ('2024', '2030')",
    );
  });

  it("uses the scenario it is given", () => {
    expect(projectionAreasSql({ dataset: "proj_wards_2030", scenario: "high", periods: [2024, 2030] })).toContain(
      "scenario = 'high'",
    );
  });

  it("rejects a period that is not a whole number", () => {
    expect(() => projectionAreasSql({ dataset: "proj_wards_2030", periods: [2024.5, 2030] })).toThrow(/whole-number/);
    expect(() => projectionAreasSql({ dataset: "proj_wards_2030", periods: [2024, Number.NaN] })).toThrow(GeoError);
  });
});

describe("periodFlags", () => {
  it("returns one flag per period, in order", () => {
    const flags = periodFlags(
      columns({ period: [2025, 2019, 2024], is_projected: [true, false, false] }),
    );
    expect(flags).toEqual([
      { period: 2019, is_projected: false },
      { period: 2024, is_projected: false },
      { period: 2025, is_projected: true },
    ]);
  });

  it("treats a period as projected if any row says so", () => {
    const flags = periodFlags(columns({ period: [2024, 2024], is_projected: [false, true] }));
    expect(flags).toEqual([{ period: 2024, is_projected: true }]);
  });

  it("rejects a JSON answer and a missing column", () => {
    expect(() => periodFlags({ json: { rows: [] } })).toThrow(/not as columns/);
    expect(() => periodFlags(columns({ period: [2024] }))).toThrow(/no "is_projected" column/);
  });
});

describe("pivotAreas", () => {
  it("pivots two rows per feature into baseline and shown values", () => {
    const areas = pivotAreas(
      columns({
        feature_id: ["KE001", "KE001", "KE002", "KE002"],
        period: [2030, 2024, 2024, 2030],
        value: [120, 100, 80, 40],
      }),
      2024,
      2030,
    );
    expect(areas.get("KE001")).toEqual({ baseline: 100, shown: 120 });
    expect(areas.get("KE002")).toEqual({ baseline: 80, shown: 40 });
  });

  it("leaves out an area with a missing value", () => {
    const areas = pivotAreas(
      columns({ feature_id: ["KE001", "KE001"], period: [2024, 2030], value: [null, 5] }),
      2024,
      2030,
    );
    expect(areas.get("KE001")).toEqual({ shown: 5 });
  });

  it("reads feature IDs given as numbers as text", () => {
    const areas = pivotAreas(columns({ feature_id: [7, 7], period: [2024, 2030], value: [1, 2] }), 2024, 2030);
    expect(areas.get("7")).toEqual({ baseline: 1, shown: 2 });
  });
});

describe("readProjection* through the client", () => {
  it("sends the periods query with the projection in the datasets list", async () => {
    const query = vi.fn(async () => columns({ period: [2024], is_projected: [false] }));
    const client = { query } as unknown as GeoClient;
    await expect(readProjectionPeriods(client, "proj_wards_2030")).resolves.toEqual([{ period: 2024, is_projected: false }]);
    expect(query).toHaveBeenCalledWith(projectionPeriodsSql("proj_wards_2030"), ["proj_wards_2030"]);
  });

  it("rejects a bad ID without calling the client", async () => {
    const query = vi.fn();
    const client = { query } as unknown as GeoClient;
    await expect(readProjectionPeriods(client, "ds_wards")).rejects.toBeInstanceOf(GeoError);
    expect(query).not.toHaveBeenCalled();
  });

  it("reads the two periods of every area", async () => {
    const query = vi.fn(async () =>
      columns({ feature_id: ["KE001", "KE001"], period: [2024, 2030], value: [10, 15] }),
    );
    const client = { query } as unknown as GeoClient;
    const areas = await readProjectionAreas(client, { dataset: "proj_wards_2030", baseline: 2024, shown: 2030 });
    expect(areas.get("KE001")).toEqual({ baseline: 10, shown: 15 });
    expect(query.mock.calls[0]).toEqual([projectionAreasSql({ dataset: "proj_wards_2030", periods: [2024, 2030] }), ["proj_wards_2030"]]);
  });
});

describe("geometryRefOf", () => {
  it("reads a boundary ID alone, with the default join key and label", () => {
    expect(geometryRefOf({ id: "proj_a", name: "A", kind: "projection", geometry_ref: "ds_wards" })).toEqual({
      dataset: "ds_wards",
      key: "pcode",
      label: "ward_name",
    });
  });

  it("reads the join key and label from an object", () => {
    expect(
      geometryRefOf({
        id: "proj_a",
        name: "A",
        kind: "projection",
        geometry_ref: { dataset: "ds_wards", code_field: "ward_code", name_field: "ward" },
      }),
    ).toEqual({ dataset: "ds_wards", key: "ward_code", label: "ward" });
  });

  it("reads the shape geo-server stores for a projection joined to a catalogue boundary", () => {
    expect(
      geometryRefOf({
        id: "proj_a",
        name: "A",
        kind: "projection",
        geometry_ref: { boundary: "bnd_ke_counties_2020", join_key: "code" },
      }),
    ).toEqual({ dataset: "bnd_ke_counties_2020", key: "code", label: "name" });
  });

  it("rejects a record with no boundary set", () => {
    expect(() => geometryRefOf({ id: "proj_a", name: "A", kind: "projection" })).toThrow(/names no boundary set/);
  });
});
