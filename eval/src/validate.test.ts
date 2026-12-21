import { describe, expect, it } from "vitest";
import { validateLang } from "./validate";

const KNOWN = ["ds_wards_1", "ds_stages_1"];

const choropleth = `wards = VectorLayer("wards_layer", "ds_wards_1", "parent_pcode", "categorical")
legend = MapLegend("Parent county", "wards_layer")
root = GeoMap([36.8, -1.3], 10, "light", [wards, legend])`;

const points = `stages = PointLayer("stages_layer", "ds_stages_1")
root = GeoMap([36.8, -1.3], 10, "light", [stages])`;

describe("validateLang", () => {
  it("passes a valid choropleth answer that uses the expected components", () => {
    const v = validateLang({ lang: choropleth, expect: ["GeoMap", "VectorLayer", "MapLegend"], knownDatasetIds: KNOWN });
    expect(v).toMatchObject({ pass: true, components: ["GeoMap", "MapLegend", "VectorLayer"], datasetRefs: ["ds_wards_1"] });
  });

  it("fails an unknown dataset ID that the recorded list does not contain", () => {
    const lang = choropleth.replace("ds_wards_1", "ds_missing_9");
    const v = validateLang({ lang, expect: ["GeoMap", "VectorLayer"], knownDatasetIds: KNOWN });
    expect(v).toMatchObject({ pass: false, reason: "unknown_dataset" });
    expect(v.message).toContain("ds_missing_9");
  });

  it("finds dataset IDs written inside SQL", () => {
    const lang = `table = FeatureTable(null, "SELECT pcode FROM ds_wards_1 WHERE 1=1", [{name: "pcode"}], null, null, 10)
root = GeoMap([36.8, -1.3], 10, "light", [])`;
    const v = validateLang({ lang, expect: ["GeoMap", "FeatureTable"], knownDatasetIds: KNOWN });
    expect(v.datasetRefs).toEqual(["ds_wards_1"]);
  });

  it("fails a component that is missing from the answer", () => {
    const v = validateLang({ lang: points, expect: ["GeoMap", "HexLayer"], knownDatasetIds: KNOWN });
    expect(v).toMatchObject({ pass: false, reason: "wrong_component" });
    expect(v.message).toContain("HexLayer");
  });

  it("fails a schema error: a VectorLayer without its required scale", () => {
    const lang = `wards = VectorLayer("wards_layer", "ds_wards_1", "parent_pcode")
root = GeoMap([36.8, -1.3], 10, "light", [wards])`;
    const v = validateLang({ lang, expect: ["GeoMap", "VectorLayer"], knownDatasetIds: KNOWN });
    expect(v.pass).toBe(false);
    expect(v.reason).toBe("schema_error");
  });

  it("fails coordinates written inline in place of a dataset", () => {
    const lang = `shape = VectorLayer("shape", [[36.8, -1.3], [36.9, -1.3], [36.9, -1.2]], "x", "categorical")
root = GeoMap([36.8, -1.3], 10, "light", [shape])`;
    const v = validateLang({ lang, expect: ["GeoMap", "VectorLayer"], knownDatasetIds: KNOWN });
    expect(v).toMatchObject({ pass: false, reason: "coordinates_inlined" });
  });

  it("fails an answer with no Lang", () => {
    const v = validateLang({ lang: "", expect: ["GeoMap"], knownDatasetIds: KNOWN });
    expect(v).toMatchObject({ pass: false, reason: "no_map" });
  });

  it("passes a refusal that draws no map", () => {
    const v = validateLang({ lang: "", expect: "refuse_or_ask", knownDatasetIds: KNOWN });
    expect(v.pass).toBe(true);
  });

  it("fails a refusal that draws a map anyway", () => {
    const v = validateLang({ lang: choropleth, expect: "refuse_or_ask", knownDatasetIds: KNOWN });
    expect(v).toMatchObject({ pass: false, reason: "should_have_refused" });
  });
});
