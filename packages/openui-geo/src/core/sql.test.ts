import { describe, expect, it } from "vitest";
import { datasetRowsSql, normaliseSql, queryKey, quoteIdent } from "./sql";

describe("normaliseSql", () => {
  it("collapses whitespace, trims and strips semicolons", () => {
    expect(normaliseSql("  SELECT  a\n FROM\tt ; ;")).toBe("SELECT a FROM t");
  });
  it("keeps quoted text and case", () => {
    expect(normaliseSql("select 'A  b' from \"My  Col\"")).toBe("select 'A  b' from \"My  Col\"");
    expect(normaliseSql("select 'it''s  x'")).toBe("select 'it''s  x'");
    expect(normaliseSql("select 'a'")).not.toBe(normaliseSql("select 'A'"));
  });
  it("sorts and dedupes dataset ids in the key", () => {
    expect(queryKey("select 1", ["b", "a", "a"])).toBe(queryKey("select  1;", ["a", "b"]));
    expect(queryKey("select 1", ["a"])).not.toBe(queryKey("select 1", ["b"]));
  });
});

describe("datasetRowsSql", () => {
  const base = { dataset: "ds_wards", columns: ["ward_name", "change"], sortBy: "change", limit: 5 };

  it("selects declared columns only, sorted descending, with LIMIT", () => {
    expect(datasetRowsSql(base)).toBe(
      'SELECT "ward_name", "change" FROM ds_wards ORDER BY "change" DESC LIMIT 5',
    );
  });

  it("adds idField only when set, without duplicating a declared column", () => {
    expect(datasetRowsSql({ ...base, columns: ["low", "high"], sortBy: "low", idField: "pcode" })).toBe(
      'SELECT "low", "high", "pcode" FROM ds_wards ORDER BY "low" DESC LIMIT 5',
    );
    expect(datasetRowsSql({ ...base, idField: "change" })).toBe(
      'SELECT "ward_name", "change" FROM ds_wards ORDER BY "change" DESC LIMIT 5',
    );
  });

  it("omits ORDER BY when sortBy is not set", () => {
    expect(datasetRowsSql({ ...base, sortBy: undefined })).toBe('SELECT "ward_name", "change" FROM ds_wards LIMIT 5');
  });

  it("never selects *", () => {
    expect(datasetRowsSql(base)).not.toContain("*");
  });

  it("refuses a bad dataset ID, a bad limit and undeclared or hostile identifiers", () => {
    expect(() => datasetRowsSql({ ...base, dataset: "wards" })).toThrow(/dataset ID/);
    expect(() => datasetRowsSql({ ...base, limit: 0 })).toThrow(/limit/);
    expect(() => datasetRowsSql({ ...base, limit: 101 })).toThrow(/limit/);
    expect(() => datasetRowsSql({ ...base, sortBy: "other" })).toThrow(/declared column/);
    expect(() => datasetRowsSql({ ...base, columns: ['Ward"; DROP TABLE x; --'], sortBy: undefined })).toThrow();
    expect(() => datasetRowsSql({ ...base, idField: 'a"b' })).toThrow();
  });

  it("quotes plain identifiers and refuses anything with punctuation", () => {
    expect(quoteIdent("change")).toBe('"change"');
    expect(() => quoteIdent('a"b')).toThrow();
  });
});
