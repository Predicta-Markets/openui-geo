import { describe, expect, it } from "vitest";
import { featureTableSchema } from "../../src/openui/FeatureTable";

const col = (name: string, extra: Record<string, unknown> = {}) => ({ name, ...extra });
const base = { dataset: "ds_wards", columns: [col("ward_name"), col("change", { format: "signed percent" })] };

describe("FeatureTable schema", () => {
  it("accepts a dataset table and a query table", () => {
    expect(featureTableSchema.safeParse(base).success).toBe(true);
    expect(
      featureTableSchema.safeParse({ query: "SELECT ward_name FROM ds_wards LIMIT 5", columns: [col("ward_name")] })
        .success,
    ).toBe(true);
    expect(featureTableSchema.safeParse({ ...base, query: "SELECT 1", sortBy: "change" }).success).toBe(true);
  });

  it("rejects coordinate arrays where a dataset or a query is expected (rule 1)", () => {
    expect(featureTableSchema.safeParse({ ...base, dataset: [36.8, -1.3] }).success).toBe(false);
    expect(featureTableSchema.safeParse({ columns: base.columns, query: [[36.8, -1.3]] }).success).toBe(false);
    expect(featureTableSchema.safeParse({ ...base, dataset: "wards" }).success).toBe(false);
  });

  it("rejects a table with neither dataset nor query", () => {
    const result = featureTableSchema.safeParse({ columns: base.columns });
    expect(result.success).toBe(false);
    expect(result.error?.issues.map((i) => i.message)).toContain("A table needs a dataset, a query, or both.");
  });

  it("rejects a sortBy that is not a listed column", () => {
    const result = featureTableSchema.safeParse({ ...base, sortBy: "nope" });
    expect(result.success).toBe(false);
    expect(result.error?.issues.map((i) => i.message)).toContain('sortBy "nope" must be one of the listed columns.');
  });

  it("rejects a highField that is not a listed column", () => {
    const result = featureTableSchema.safeParse({
      ...base,
      columns: [col("low", { format: "range", highField: "high" })],
    });
    expect(result.success).toBe(false);
    expect(result.error?.issues.map((i) => i.message)).toContain('highField "high" must be one of the listed columns.');
  });

  it("rejects an idField that is not an identifier", () => {
    expect(featureTableSchema.safeParse({ ...base, idField: 'feature"; --' }).success).toBe(false);
    expect(featureTableSchema.safeParse({ ...base, idField: "feature_id" }).success).toBe(true);
  });

  it("keeps limit between 1 and 100 and rejects unknown formats", () => {
    expect(featureTableSchema.safeParse({ ...base, limit: 0 }).success).toBe(false);
    expect(featureTableSchema.safeParse({ ...base, limit: 101 }).success).toBe(false);
    expect(featureTableSchema.safeParse({ ...base, limit: 10 }).success).toBe(true);
    expect(featureTableSchema.safeParse({ columns: [col("x", { format: "bogus" })], dataset: "ds_a" }).success).toBe(
      false,
    );
  });
});
