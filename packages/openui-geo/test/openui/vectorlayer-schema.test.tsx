import { describe, expect, it } from "vitest";
import { DATASET_ID } from "../../src/openui/ids";
import { vectorLayerProps, vectorLayerRules } from "../../src/openui/VectorLayer.schema";

const sequential = {
  id: "density",
  dataset: "ds_wards",
  colorBy: "pop",
  scale: "sequential",
  breaks: [0, 500, 1000, 1500],
};
const diverging = {
  id: "change",
  dataset: "ds_wards",
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};
const categorical = {
  id: "landuse",
  dataset: "ds_wards",
  colorBy: "landuse",
  scale: "categorical",
  categories: ["Farmland", "Water"],
};

const parse = (base: Record<string, unknown>, overrides: Record<string, unknown> = {}) =>
  vectorLayerProps.safeParse({ ...base, ...overrides });

describe("VectorLayer schema", () => {
  it("accepts a valid layer of each scale", () => {
    expect(parse(sequential).success).toBe(true);
    expect(parse(diverging).success).toBe(true);
    expect(parse(categorical).success).toBe(true);
  });

  it("requires a scale, and rejects an unknown one", () => {
    expect(vectorLayerProps.safeParse({ ...sequential, scale: undefined }).success).toBe(false);
    expect(parse(sequential, { scale: "rainbow" }).success).toBe(false);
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
      expect(parse(sequential, { dataset }).success).toBe(false);
    });

    it.each(["ds_wards", "proj_x", "bnd_z"])("accepts %s", (dataset) => {
      expect(DATASET_ID.test(dataset)).toBe(true);
      expect(parse(sequential, { dataset }).success).toBe(true);
    });
  });

  it("rejects unknown keys", () => {
    expect(parse(diverging, { units: "%" }).success).toBe(false);
    expect(parse(diverging, { projected: true }).success).toBe(false);
  });

  it("requires an id that matches the identifier pattern", () => {
    expect(parse(diverging, { id: undefined }).success).toBe(false);
    expect(parse(diverging, { id: "Change Layer" }).success).toBe(false);
    expect(parse(diverging, { id: "1change" }).success).toBe(false);
  });

  describe("numeric scales take breaks or classes, exactly one", () => {
    it("rejects both and neither", () => {
      expect(parse(sequential, { breaks: undefined, classes: undefined }).success).toBe(false);
      expect(parse(sequential, { classes: { count: 3, min: 0, max: 9 } }).success).toBe(false);
      expect(parse(sequential, { breaks: undefined, classes: { count: 3, min: 0, max: 9 } }).success).toBe(true);
    });

    it("takes 3 to 6 breaks, including both outer ends, strictly ascending", () => {
      expect(parse(sequential, { breaks: [0, 1] }).success).toBe(false);
      expect(parse(sequential, { breaks: [0, 1, 2, 3, 4, 5, 6] }).success).toBe(false);
      expect(parse(sequential, { breaks: [0, 2, 2] }).success).toBe(false);
      expect(parse(sequential, { breaks: [0, 1, 2, 3, 4, 5] }).success).toBe(true);
    });

    it("takes 2 to 5 equal-width classes with min below max", () => {
      expect(parse(sequential, { breaks: undefined, classes: { count: 6, min: 0, max: 9 } }).success).toBe(false);
      expect(parse(sequential, { breaks: undefined, classes: { count: 5, min: 9, max: 9 } }).success).toBe(false);
      expect(parse(sequential, { breaks: undefined, classes: { count: 5, min: 0, max: 9 } }).success).toBe(true);
    });

    it("rejects a non-finite break", () => {
      expect(parse(sequential, { breaks: [0, 1, Number.POSITIVE_INFINITY] }).success).toBe(false);
    });
  });

  describe("a diverging scale is centred on 0", () => {
    it("accepts the mockup's breaks: one class below 0, three above", () => {
      expect(parse(diverging, { breaks: [-5, 0, 10, 20, 30] }).success).toBe(true);
    });

    it("requires 0 among the breaks", () => {
      expect(parse(diverging, { breaks: [-5, 5, 10] }).success).toBe(false);
    });

    it("takes 1 or 2 classes below 0 and 1 to 4 above", () => {
      expect(parse(diverging, { breaks: [-10, -5, 0, 10] }).success).toBe(true); // 2 below, 1 above
      expect(parse(diverging, { breaks: [-15, -10, -5, 0, 10] }).success).toBe(false); // 3 below
      expect(parse(diverging, { breaks: [-5, 0, 10, 20, 30, 40] }).success).toBe(true); // 1 below, 4 above
      expect(parse(diverging, { breaks: [-5, 0, 10, 20, 30, 40, 50] }).success).toBe(false); // 5 above
      expect(parse(diverging, { breaks: [0, 10, 20, 30] }).success).toBe(false); // none below 0
      expect(parse(diverging, { breaks: [0, 10] }).success).toBe(false); // too few breaks
    });

    it("takes equal classes with min = -max and a count of 2 or 4", () => {
      expect(parse(diverging, { breaks: undefined, classes: { count: 4, min: -20, max: 20 } }).success).toBe(true);
      expect(parse(diverging, { breaks: undefined, classes: { count: 4, min: -20, max: 10 } }).success).toBe(false);
      expect(parse(diverging, { breaks: undefined, classes: { count: 3, min: -20, max: 20 } }).success).toBe(false);
      expect(parse(diverging, { breaks: undefined, classes: { count: 6, min: -20, max: 20 } }).success).toBe(false);
    });
  });

  describe("categorical", () => {
    it("takes 1 to 4 unique categories, and no breaks or classes", () => {
      expect(parse(categorical).success).toBe(true);
      expect(parse(categorical, { categories: ["a"] }).success).toBe(true);
      expect(parse(categorical, { categories: [] }).success).toBe(false);
      expect(parse(categorical, { categories: ["a", "b", "c", "d", "e"] }).success).toBe(false);
      expect(parse(categorical, { categories: ["a", "a"] }).success).toBe(false);
      expect(parse(categorical, { breaks: [1, 2] }).success).toBe(false);
      expect(parse(categorical, { categories: undefined }).success).toBe(false);
    });

    it("accepts numeric categories, but not a mix of text and numbers", () => {
      expect(parse(categorical, { categories: [1, 2, 3] }).success).toBe(true);
      expect(parse(categorical, { categories: ["1", 2] }).success).toBe(false);
    });

    it("rejects non-integer numeric categories (MapLibre match labels must be integers)", () => {
      expect(parse(categorical, { categories: [0.5, 1.5] }).success).toBe(false);
      expect(parse(categorical, { categories: [1, 2.5] }).success).toBe(false);
    });

    it("rejects categories on a numeric scale", () => {
      expect(parse(sequential, { categories: ["a"] }).success).toBe(false);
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
        expect(parse(sequential, { filter: f }).success, JSON.stringify(f)).toBe(true);
      }
    });

    it("rejects an array value for any op but in, and a single value for in", () => {
      expect(parse(sequential, { filter: { column: "pcode", op: "eq", value: ["KE001"] } }).success).toBe(false);
      expect(parse(sequential, { filter: { column: "pcode", op: "in", value: "KE001" } }).success).toBe(false);
    });

    it("rejects an unknown op, an unknown key and an empty or oversize list", () => {
      expect(parse(sequential, { filter: { column: "pop", op: "like", value: "x" } }).success).toBe(false);
      expect(parse(sequential, { filter: { column: "pop", op: "eq", value: 1, sql: "1=1" } }).success).toBe(false);
      expect(parse(sequential, { filter: { column: "pcode", op: "in", value: [] } }).success).toBe(false);
      expect(
        parse(sequential, { filter: { column: "pcode", op: "in", value: Array.from({ length: 51 }, (_, i) => `K${i}`) } })
          .success,
      ).toBe(false);
    });

    it("rejects a mixed list and a boolean compared with lt", () => {
      expect(parse(sequential, { filter: { column: "pcode", op: "in", value: ["a", 1] } }).success).toBe(false);
      expect(parse(sequential, { filter: { column: "pop", op: "lt", value: true } }).success).toBe(false);
    });

    it("accepts integers in an in list and rejects non-integers (MapLibre match labels)", () => {
      expect(parse(sequential, { filter: { column: "pop", op: "in", value: [1, 2] } }).success).toBe(true);
      expect(parse(sequential, { filter: { column: "pop", op: "in", value: [2.5] } }).success).toBe(false);
      expect(parse(sequential, { filter: { column: "pop", op: "in", value: [1, 2.5] } }).success).toBe(false);
    });

    it("rejects repeated values in an in list (MapLibre match labels must be unique)", () => {
      for (const value of [["a", "a"], [1, 1]]) {
        const out = parse(sequential, { filter: { column: "pcode", op: "in", value } });
        expect(out.success, JSON.stringify(value)).toBe(false);
        expect(out.success ? [] : out.error.issues.map((i) => [i.path.join("."), i.message])).toContainEqual([
          "filter.value",
          "List values must be unique",
        ]);
      }
      expect(parse(sequential, { filter: { column: "pcode", op: "in", value: ["a", "b"] } }).success).toBe(true);
      expect(parse(sequential, { filter: { column: "pop", op: "in", value: [1, 2] } }).success).toBe(true);
    });

    it("rejects repeated in-list values in the component's re-check too", () => {
      const out = vectorLayerRules.safeParse({ ...sequential, filter: { column: "pcode", op: "in", value: ["a", "a"] } });
      expect(out.success).toBe(false);
    });

    it("keeps a string that looks like an expression as a plain literal", () => {
      const out = parse(sequential, { filter: { column: "pcode", op: "eq", value: "['get','x']" } });
      expect(out.success).toBe(true);
      expect(out.success && out.data.filter?.value).toBe("['get','x']");
    });

    it("rejects a string over 200 characters", () => {
      expect(parse(sequential, { filter: { column: "pcode", op: "eq", value: "x".repeat(201) } }).success).toBe(false);
    });
  });

  it("rejects a bad column name for colorBy and label", () => {
    expect(parse(sequential, { colorBy: "Change Pct" }).success).toBe(false);
    expect(parse(sequential, { label: "ward name" }).success).toBe(false);
  });
});

describe("VectorLayer levels (OUG-32)", () => {
  const levels = ["bnd_ke_adm2_2022", "bnd_ke_adm3_2022"];

  it("accepts 2 to 4 boundary IDs, coarse to fine", () => {
    expect(parse(sequential, { levels }).success).toBe(true);
    expect(parse(sequential, { levels: [...levels, "bnd_ke_adm4_2022"] }).success).toBe(true);
    expect(parse(sequential, { levels: [...levels, "bnd_a_2022", "bnd_b_2022", "bnd_c_2022"] }).success).toBe(false);
  });

  it("refuses a single level, a repeated level and an unknown ID shape", () => {
    expect(parse(sequential, { levels: ["bnd_ke_adm2_2022"] }).success).toBe(false);
    expect(parse(sequential, { levels: [levels[0], levels[0]] }).success).toBe(false);
    expect(parse(sequential, { levels: ["KE047A", "bnd_ke_adm3_2022"] }).success).toBe(false);
  });

  it("refuses coordinates and dataset IDs in levels (rule 1)", () => {
    expect(parse(sequential, { levels: [[36.8, -1.3], [36.9, -1.2]] }).success).toBe(false);
    expect(parse(sequential, { levels: ["ds_wards", "bnd_ke_adm3_2022"] }).success).toBe(false);
    expect(parse(sequential, { levels: [{ type: "FeatureCollection" }, "bnd_ke_adm3_2022"] }).success).toBe(false);
  });

  it("keeps levels optional, so a layer without it is the same as before", () => {
    expect(parse(sequential).success).toBe(true);
    expect(parse(diverging, { levels: undefined }).success).toBe(true);
  });
});
