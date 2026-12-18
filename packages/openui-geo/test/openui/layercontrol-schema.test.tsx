import { describe, expect, it } from "vitest";
import { geoComponents } from "../../src/openui";
import { geoChildren } from "../../src/openui/children";
import { LayerControl, layerControlProps } from "../../src/openui/LayerControl";

describe("LayerControl schema", () => {
  it("accepts no props, and every prop set", () => {
    expect(layerControlProps.safeParse({}).success).toBe(true);
    expect(layerControlProps.safeParse({ layers: ["change_by_ward", "base"], allowReorder: false, showOpacity: true }).success).toBe(true);
  });

  it("accepts null for the skipped positional slots", () => {
    expect(layerControlProps.safeParse({ layers: null, allowReorder: null, showOpacity: null }).success).toBe(true);
  });

  it("rejects a layer id that is not a valid id, an empty list and more than 8 ids", () => {
    expect(layerControlProps.safeParse({ layers: ["Bad Id"] }).success).toBe(false);
    expect(layerControlProps.safeParse({ layers: [] }).success).toBe(false);
    expect(layerControlProps.safeParse({ layers: Array.from({ length: 9 }, (_, i) => `l${i}`) }).success).toBe(false);
  });

  it("rejects an unknown key", () => {
    expect(layerControlProps.safeParse({ colour: "red" }).success).toBe(false);
  });

  it("is a control: registered, in geoComponents, and not one of the layers", () => {
    expect(geoComponents).toContain(LayerControl);
    expect(geoChildren().find((c) => c.component.name === "LayerControl")?.kind).toBe("control");
  });
});
