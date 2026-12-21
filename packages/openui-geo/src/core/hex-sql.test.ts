import { describe, expect, it } from "vitest";
import { GeoError } from "./errors";
import { hexSql, quoteMetric } from "./hex-sql";

const err = (fn: () => unknown) => {
  try {
    fn();
  } catch (e) {
    return e as GeoError;
  }
  throw new Error("expected a throw");
};

describe("hexSql", () => {
  it("builds the count aggregation over a dataset at resolution 8 by default", () => {
    const r = hexSql({ dataset: "ds_stages_sample" });
    expect(r.sql).toBe(
      'SELECT h3_h3_to_string(h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), 8)) AS h3, count(*) AS value FROM ds_stages_sample GROUP BY 1',
    );
    expect(r.datasets).toEqual(["ds_stages_sample"]);
  });

  it("aggregates a metric column with sum, mean and max", () => {
    expect(hexSql({ dataset: "ds_stages_sample", metric: "registrations", aggregation: "sum" }).sql).toContain('CAST(sum("registrations") AS DOUBLE) AS value');
    expect(hexSql({ dataset: "ds_stages_sample", metric: "registrations", aggregation: "mean" }).sql).toContain('CAST(avg("registrations") AS DOUBLE) AS value');
    expect(hexSql({ dataset: "ds_stages_sample", metric: "registrations", aggregation: "max" }).sql).toContain('CAST(max("registrations") AS DOUBLE) AS value');
  });

  it("wraps a query as a subquery and strips trailing semicolons and whitespace first", () => {
    const r = hexSql({ query: "SELECT * FROM ds_stages_sample WHERE registrations > 100 ;\n  ; ", resolution: 6 });
    expect(r.sql).toBe(
      "SELECT h3_h3_to_string(h3_latlng_to_cell(ST_Y(geometry), ST_X(geometry), 6)) AS h3, count(*) AS value FROM (SELECT * FROM ds_stages_sample WHERE registrations > 100) AS src GROUP BY 1",
    );
    expect(r.datasets).toBeUndefined();
  });

  it("quotes a hostile metric name as one identifier, never as SQL", () => {
    const hostile = 'x"; DROP TABLE ds_stages_sample; --';
    const r = hexSql({ dataset: "ds_stages_sample", metric: hostile, aggregation: "sum" });
    expect(r.sql).toContain(`sum("x""; DROP TABLE ds_stages_sample; --")`);
    // Outside the quoted identifier there is no semicolon, so nothing after it runs as SQL.
    expect(r.sql.replace(quoteMetric(hostile), "")).not.toMatch(/;/);
    expect(quoteMetric(hostile)).toBe('"x""; DROP TABLE ds_stages_sample; --"');
  });

  it("accepts resolutions 4 to 10 and rejects everything else", () => {
    for (const resolution of [4, 10]) expect(() => hexSql({ dataset: "ds_a", resolution })).not.toThrow();
    for (const resolution of [3, 11, 8.5, Number.NaN]) {
      expect(err(() => hexSql({ dataset: "ds_a", resolution })).code).toBe("invalid_props");
    }
  });

  it("needs exactly one of dataset or query, a metric for sum, mean and max, and a dataset ID", () => {
    expect(err(() => hexSql({})).code).toBe("invalid_props");
    expect(err(() => hexSql({ dataset: "ds_a", query: "SELECT 1" })).code).toBe("invalid_props");
    expect(err(() => hexSql({ dataset: "ds_a", aggregation: "sum" })).code).toBe("invalid_props");
    expect(err(() => hexSql({ dataset: "ds_a", aggregation: "sum", metric: "count" })).code).toBe("invalid_props");
    expect(err(() => hexSql({ dataset: "wards" })).code).toBe("query_rejected");
    expect(err(() => hexSql({ dataset: "ds_a", aggregation: "median" as never })).code).toBe("invalid_props");
  });
});
