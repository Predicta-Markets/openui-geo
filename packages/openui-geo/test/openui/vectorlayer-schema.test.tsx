import { describe, expect, it } from "vitest";
import { DATASET_ID } from "../../src/openui/ids";
import { vectorLayerProps } from "../../src/openui/VectorLayer.schema";

const valid = {
  id: "change",
  dataset: "ds_wards",
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};

const parse = (overrides: Record<string, unknown>) => vectorLayerProps.safeParse({ ...valid, ...overrides });

describe("VectorLayer schema", () => {
  it("accepts a valid layer", () => {
    expect(parse({}).success).toBe(true);
  });

  describe("dataset is a dataset ID only (rule 1)", () => {
    it.each([
      ["a bare number array", [36.8, -1.3]],
      ["a nested coordinate array", [[[36.8, -1.3], [36.9, -1.3], [36.9, -1.2]]]],
      ["a GeoJSON Feature", { type: "Feature", geometry: { type: "Point", coordinates: [36.8, -1.3] }, properties: {} }],
      ["a GeoJSON FeatureCollection", { type: "FeatureCollection", features: [] }],
      ["a JSON-looking string", '{"type":"Point","coordinates":[36.8,-1.3]}'],
      ["an ID without a prefix", "wards"],
      ["a SQL string", "SELECT * FROM wards"],
    ])("rejects %s", (_, dataset) => {
      expect(parse({ dataset }).success).toBe(false);
    });

    it.each(["ds_wards", "proj_x", "bnd_z"])("accepts %s", (dataset) => {
      expect(DATASET_ID.test(dataset)).toBe(true);
      expect(parse({ dataset }).success).toBe(true);
    });
  });

  it("rejects unknown keys", () => {
    expect(parse({ units: "%" }).success).toBe(false);
    expect(parse({ projected: true }).success).toBe(false);
  });

  it("requires an id that matches the identifier pattern", () => {
    expect(vectorLayerProps.safeParse({ ...valid, id: undefined }).success).toBe(false);
    expect(parse({ id: "Change Layer" }).success).toBe(false);
    expect(parse({ id: "1change" }).success).toBe(false);
  });

  it("takes breaks or classes, not both and not neither", () => {
    expect(parse({ breaks: undefined }).success).toBe(false);
    expect(parse({ classes: { count: 4, min: -20, max: 20 } }).success).toBe(false);
    expect(parse({ breaks: undefined, classes: { count: 4, min: -20, max: 20 } }).success).toBe(true);
  });

  it("checks breaks: 2 to 8 finite ascending numbers", () => {
    expect(parse({ breaks: [0] }).success).toBe(false);
    expect(parse({ breaks: [0, 0, 5] }).success).toBe(false);
    expect(parse({ breaks: [-5, 0, Number.POSITIVE_INFINITY] }).success).toBe(false);
  });

  it("checks classes: count 2 to 7, min below max", () => {
    expect(parse({ breaks: undefined, classes: { count: 8, min: -20, max: 20 } }).success).toBe(false);
    expect(parse({ breaks: undefined, classes: { count: 4, min: 20, max: 20 } }).success).toBe(false);
  });

  it("requires a diverging scale to have 0 among its breaks, and min = -max with an even count for classes", () => {
    expect(parse({ breaks: [-5, 5] }).success).toBe(false);
    expect(parse({ breaks: undefined, classes: { count: 4, min: -20, max: 10 } }).success).toBe(false);
    expect(parse({ breaks: undefined, classes: { count: 3, min: -20, max: 20 } }).success).toBe(false);
  });

  describe("categorical", () => {
    const categorical = { scale: "categorical", breaks: undefined, categories: ["Farmland", "Water"] };
    it("takes categories and no breaks or classes", () => {
      expect(parse(categorical).success).toBe(true);
      expect(parse({ ...categorical, breaks: [1, 2] }).success).toBe(false);
      expect(parse({ ...categorical, categories: undefined }).success).toBe(false);
      expect(parse({ ...categorical, categories: ["a", "a"] }).success).toBe(false);
    });

    it("rejects categories on a numeric scale", () => {
      expect(parse({ categories: ["a"] }).success).toBe(false);
    });
  });

  describe("filter", () => {
    it("accepts one condition per op", () => {
      for (const f of [
        { column: "pcode", op: "eq", value: "KE001" },
        { column: "pop", op: "ne", value: 0 },
        { column: "pop", op: "lt", value: 10 },
        { column: "pop", op: "lte", value: 10 },
        { column: "pop", op: "gt", value: 10 },
        { column: "pop", op: "gte", value: 10 },
        { column: "active", op: "eq", value: true },
        { column: "pcode", op: "in", value: ["KE001", "KE002"] },
      ]) {
        expect(parse({ filter: f }).success, JSON.stringify(f)).toBe(true);
      }
    });

    it("rejects an array value for any op but in", () => {
      expect(parse({ filter: { column: "pcode", op: "eq", value: ["KE001"] } }).success).toBe(false);
    });

    it("rejects a single value for in", () => {
      expect(parse({ filter: { column: "pcode", op: "in", value: "KE001" } }).success).toBe(false);
    });

    it("rejects an unknown op, an unknown key and an empty or oversize list", () => {
      expect(parse({ filter: { column: "pop", op: "like", value: "x" } }).success).toBe(false);
      expect(parse({ filter: { column: "pop", op: "eq", value: 1, sql: "1=1" } }).success).toBe(false);
      expect(parse({ filter: { column: "pcode", op: "in", value: [] } }).success).toBe(false);
      expect(parse({ filter: { column: "pcode", op: "in", value: Array.from({ length: 51 }, (_, i) => `K${i}`) } }).success).toBe(false);
    });

    it("rejects a mixed list and a boolean compared with lt", () => {
      expect(parse({ filter: { column: "pcode", op: "in", value: ["a", 1] } }).success).toBe(false);
      expect(parse({ filter: { column: "pop", op: "lt", value: true } }).success).toBe(false);
    });

    it("keeps a string that looks like an expression as a plain literal", () => {
      const out = parse({ filter: { column: "pcode", op: "eq", value: "['get','x']" } });
      expect(out.success).toBe(true);
      expect(out.success && out.data.filter?.value).toBe("['get','x']");
    });

    it("rejects a string over 200 characters", () => {
      expect(parse({ filter: { column: "pcode", op: "eq", value: "x".repeat(201) } }).success).toBe(false);
    });
  });

  it("rejects a bad column name for colorBy and label", () => {
    expect(parse({ colorBy: "Change Pct" }).success).toBe(false);
    expect(parse({ label: "ward name" }).success).toBe(false);
  });
});
