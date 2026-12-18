import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import { datasetSql, queryBody } from "./query-contract";

describe("query contract", () => {
  it("uses the dataset ID as the table name, with no double prefix", () => {
    expect(datasetSql("ds_wards_2022")).toBe("SELECT * FROM ds_wards_2022");
    expect(datasetSql("ds_stages_sample")).not.toContain("ds_ds_");
  });

  it("rejects IDs that are not dataset IDs, before any SQL is built", () => {
    for (const bad of ["ds-x", "ds_X", "wards", "ds_a;DROP", "ds_", ""]) {
      expect(() => datasetSql(bad), bad).toThrow(GeoError);
    }
    const err = (() => {
      try {
        datasetSql("ds_a;DROP");
      } catch (e) {
        return e;
      }
    })();
    expect(err).toMatchObject({ code: "query_rejected" });
  });

  it("always asks for Arrow", () => {
    expect(queryBody("SELECT 1", ["ds_x"])).toEqual({ sql: "SELECT 1", datasets: ["ds_x"], format: "arrow" });
  });
});
