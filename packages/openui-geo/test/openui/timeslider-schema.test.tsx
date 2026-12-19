import { describe, expect, it } from "vitest";
import { geoComponents } from "../../src/openui";
import { geoChildren } from "../../src/openui/children";
import { TimeSlider, timeSliderProps } from "../../src/openui/TimeSlider";

describe("TimeSlider schema", () => {
  it("accepts a dataset ID alone, and every optional prop set", () => {
    expect(timeSliderProps.safeParse({ dataset: "proj_wards" }).success).toBe(true);
    expect(
      timeSliderProps.safeParse({ dataset: "proj_wards", periodField: "year", autoplay: true, step: "month", initial: "2024-03-01" })
        .success,
    ).toBe(true);
    expect(timeSliderProps.safeParse({ dataset: "proj_wards", initial: 2024 }).success).toBe(true);
  });

  it("accepts null for the skipped positional slots", () => {
    expect(
      timeSliderProps.safeParse({ dataset: "proj_wards", periodField: null, autoplay: null, step: null, initial: null }).success,
    ).toBe(true);
  });

  it("rejects a missing dataset", () => {
    expect(timeSliderProps.safeParse({}).success).toBe(false);
    expect(timeSliderProps.safeParse({ periodField: "period" }).success).toBe(false);
  });

  it("rejects coordinates or an array of numbers where a dataset is expected (rule 1)", () => {
    expect(timeSliderProps.safeParse({ dataset: [36.8, -1.3] }).success).toBe(false);
    expect(timeSliderProps.safeParse({ dataset: [[36.8, -1.3]] }).success).toBe(false);
    expect(timeSliderProps.safeParse({ dataset: "36.8,-1.3" }).success).toBe(false);
  });

  it("rejects a dataset ID with the wrong prefix or characters", () => {
    expect(timeSliderProps.safeParse({ dataset: "Wards Table" }).success).toBe(false);
  });

  it("rejects a step other than year or month, and a malformed initial period", () => {
    expect(timeSliderProps.safeParse({ dataset: "proj_wards", step: "day" }).success).toBe(false);
    expect(timeSliderProps.safeParse({ dataset: "proj_wards", initial: "Q1 2024" }).success).toBe(false);
    expect(timeSliderProps.safeParse({ dataset: "proj_wards", initial: "2024-3-1" }).success).toBe(false);
  });

  it("rejects an unknown key and an invalid period column name", () => {
    expect(timeSliderProps.safeParse({ dataset: "proj_wards", colour: "red" }).success).toBe(false);
    expect(timeSliderProps.safeParse({ dataset: "proj_wards", periodField: "Period Col" }).success).toBe(false);
  });

  it("is a control: registered, in geoComponents, and not one of the layers", () => {
    expect(geoComponents).toContain(TimeSlider);
    expect(geoChildren().find((c) => c.component.name === "TimeSlider")?.kind).toBe("control");
  });
});
