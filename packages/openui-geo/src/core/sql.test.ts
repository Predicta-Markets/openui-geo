import { describe, expect, it } from "vitest";
import { normaliseSql, queryKey } from "./sql";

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
