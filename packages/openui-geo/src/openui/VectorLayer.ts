// OpenUI registration for VectorLayer. The schema is the public contract; the component checks it
// again before drawing (rule 1: a coordinate or GeoJSON `dataset` never reaches the map).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { VectorLayer as CoreVectorLayer, type VectorLayerProps } from "../core/VectorLayer";
import { registerGeoChild } from "./children";
import { layerOptions } from "./layer-props";
import { vectorLayerProps, vectorLayerRules } from "./VectorLayer.schema";

export const VectorLayer = defineComponent({
  name: "VectorLayer",
  props: vectorLayerProps,
  description:
    "Colours an area dataset by a column (numeric: sequential or diverging, centred on 0; or categorical) on a map. The dataset is a dataset ID, never coordinates. Projection datasets draw with dashed outlines.",
  component: ({ props }) => {
    const parsed = vectorLayerRules.safeParse(props);
    if (!parsed.success) {
      return createElement(
        "div",
        { role: "alert", style: { color: "#991b1b", fontSize: 12 } },
        parsed.error.issues.map((i) => `${i.path.join(".") || "layer"}: ${i.message}`).join(" "),
      );
    }
    // Null means absent: layerOptions turns the shared props' nulls into undefined. The cast covers
    // the other nullable keys OpenUI passes, which the core component has never seen as null.
    return createElement(CoreVectorLayer, { ...parsed.data, ...layerOptions(parsed.data) } as VectorLayerProps);
  },
});

registerGeoChild(VectorLayer, "layer");
