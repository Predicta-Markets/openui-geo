// OpenUI registration for RasterLayer. The schema is the public contract; the component checks it
// again before drawing (rule 1: a coordinate or URL `dataset` never reaches the map).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { RasterLayer as CoreRasterLayer, type RasterLayerProps } from "../core/RasterLayer";
import { registerGeoChild } from "./children";
import { layerOptions } from "./layer-props";
import { rasterLayerProps } from "./RasterLayer.schema";

export const RasterLayer = defineComponent({
  name: "RasterLayer",
  props: rasterLayerProps,
  description:
    "Draws a raster dataset (imagery, rainfall, elevation) with a named colormap and a fixed range, with a continuous legend via MapLegend. The dataset is a dataset ID, never coordinates or a URL.",
  component: ({ props }) => {
    const parsed = rasterLayerProps.safeParse(props);
    if (!parsed.success) {
      return createElement(
        "div",
        { role: "alert", style: { color: "#991b1b", fontSize: 12 } },
        parsed.error.issues.map((i) => `${i.path.join(".") || "layer"}: ${i.message}`).join(" "),
      );
    }
    // Null means absent: layerOptions turns the shared props' nulls into undefined (see VectorLayer.ts).
    return createElement(CoreRasterLayer, { ...parsed.data, ...layerOptions(parsed.data) } as RasterLayerProps);
  },
});

registerGeoChild(RasterLayer, "layer");
