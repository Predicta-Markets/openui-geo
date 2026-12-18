import { describe, expect, it } from "vitest";
import { layerOptions, layerPropProblems, layerProps } from "../../src/openui/layer-props";
import { PointLayerDefinition } from "../../src/openui/PointLayer";
import { vectorLayerProps, vectorLayerRules } from "../../src/openui/VectorLayer.schema";

const vector = {
  id: "change",
  dataset: "ds_wards",
  colorBy: "change_pct",
  scale: "diverging",
  breaks: [-5, 0, 10],
};
const point = { id: "sites", dataset: "ds_stages_sample" };
const everyShared = {
  opacity: 0.5,
  visible: false,
  order: 3,
  beforeLabels: true,
  minZoom: 2,
  maxZoom: 9,
};

describe("shared layer props", () => {
  it("keeps opacity in 0 to 1 and zoom in 0 to 22 in the schema", () => {
    const schema = vectorLayerProps;
    expect(schema.safeParse({ ...vector, opacity: 1.2 }).success).toBe(false);
    expect(schema.safeParse({ ...vector, opacity: -0.1 }).success).toBe(false);
    expect(schema.safeParse({ ...vector, opacity: 0 }).success).toBe(true);
    expect(schema.safeParse({ ...vector, opacity: 1 }).success).toBe(true);
    expect(schema.safeParse({ ...vector, maxZoom: 23 }).success).toBe(false);
    expect(layerProps.minZoom.safeParse(-1).success).toBe(false);
  });

  it("reports minZoom above maxZoom, and an out-of-range opacity, as problems", () => {
    expect(layerPropProblems({ minZoom: 9, maxZoom: 2 })).toEqual(["minZoom: minZoom must be at most maxZoom"]);
    expect(layerPropProblems({ opacity: 2 })).toEqual(["opacity: Use a number from 0 to 1"]);
    expect(layerPropProblems({ minZoom: 2, maxZoom: 2 })).toEqual([]);
    expect(layerPropProblems({})).toEqual([]);
  });

  it("maps nulls from skipped positional slots to absent values", () => {
    expect(layerOptions({ opacity: null, visible: false, order: null, minZoom: 4 })).toEqual({
      opacity: undefined,
      visible: false,
      order: undefined,
      beforeLabels: undefined,
      minZoom: 4,
      maxZoom: undefined,
    });
  });

  it("accepts a VectorLayer with every shared prop, nulls included, in the strict rules", () => {
    expect(vectorLayerProps.safeParse({ ...vector, ...everyShared }).success).toBe(true);
    expect(vectorLayerRules.safeParse({ ...vector, ...everyShared }).success).toBe(true);
    expect(vectorLayerProps.safeParse({ ...vector, opacity: null, visible: null, order: null, beforeLabels: null, minZoom: null, maxZoom: null }).success).toBe(true);
    const sequential = { id: "d", dataset: "ds_wards", colorBy: "pop", scale: "sequential", breaks: [0, 5, 10], ...everyShared };
    expect(vectorLayerRules.safeParse(sequential).success).toBe(true);
    const categorical = { id: "l", dataset: "ds_wards", colorBy: "landuse", scale: "categorical", categories: ["a", "b"], ...everyShared };
    expect(vectorLayerRules.safeParse(categorical).success).toBe(true);
  });

  it("rejects an unknown key on a VectorLayer", () => {
    expect(vectorLayerProps.safeParse({ ...vector, bogus: 1 }).success).toBe(false);
    expect(vectorLayerRules.safeParse({ ...vector, bogus: 1 }).success).toBe(false);
  });

  it("rejects minZoom above maxZoom in the VectorLayer schema", () => {
    expect(vectorLayerRules.safeParse({ ...vector, minZoom: 9, maxZoom: 2 }).success).toBe(false);
  });

  it("accepts the shared props on a PointLayer and keeps its own id rule", () => {
    expect(PointLayerDefinition.props.safeParse({ ...point, ...everyShared }).success).toBe(true);
    expect(PointLayerDefinition.props.safeParse({ ...point, opacity: null, order: null }).success).toBe(true);
    expect(PointLayerDefinition.props.safeParse({ ...point, opacity: 2 }).success).toBe(false);
    expect(PointLayerDefinition.props.safeParse({ ...point, minZoom: 9, maxZoom: 2 }).success).toBe(false);
    expect(PointLayerDefinition.props.safeParse({ ...point, id: "" }).success).toBe(false);
  });
});
