import { describe, expect, it } from "vitest";
import { geoComponents } from "../../src/openui";
import { GeographyMatchReview, geographyMatchProps } from "../../src/openui/GeographyMatchReview";

describe("GeographyMatchReview schema", () => {
  it("accepts one join dataset ID", () => {
    expect(geographyMatchProps.safeParse({ join: "ds_3f2a9c" }).success).toBe(true);
  });

  it("rejects rows, coordinates and other IDs: the model passes an ID only", () => {
    expect(geographyMatchProps.safeParse({ join: [["Westlands", 1]] }).success).toBe(false);
    expect(geographyMatchProps.safeParse({ join: [36.82, -1.28] }).success).toBe(false);
    expect(geographyMatchProps.safeParse({ join: "bnd_ke_adm3_2022" }).success).toBe(false);
    expect(geographyMatchProps.safeParse({ join: "ds_Bad ID" }).success).toBe(false);
  });

  it("rejects an unknown key", () => {
    expect(geographyMatchProps.safeParse({ join: "ds_3f2a9c", rows: [] }).success).toBe(false);
  });

  it("is registered as a component of the library", () => {
    expect(geoComponents).toContain(GeographyMatchReview);
  });
});
