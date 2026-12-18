// OpenUI registration for LayerControl. A control, not a layer: it is not counted in the 8 layers.
// Public contract (rule 5): every prop is optional, so the change is additive (minor).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { LayerControl as CoreLayerControl } from "../core/LayerControl";
import { registerGeoChild } from "./children";
import { LAYER_ID } from "./VectorLayer.schema";

export const layerControlProps = z
  .object({
    layers: z
      .array(z.string().regex(LAYER_ID, "Use the layer's id"))
      .min(1)
      .max(8)
      .nullish()
      .describe("Ids of the layers to list, in any order. Default: every layer on the map."),
    allowReorder: z.boolean().nullish().describe("Whether users can reorder layers. Default true."),
    showOpacity: z.boolean().nullish().describe("Whether each layer has an opacity slider. Default true."),
  })
  .strict();

export const LayerControl = defineComponent({
  name: "LayerControl",
  props: layerControlProps,
  description:
    "A panel on the map to show, hide, fade and reorder its layers. Works locally in the browser and never calls the model. Place it inside a GeoMap.",
  component: ({ props }) =>
    createElement(CoreLayerControl, {
      layers: props.layers ?? undefined,
      allowReorder: props.allowReorder ?? undefined,
      showOpacity: props.showOpacity ?? undefined,
    }),
});

registerGeoChild(LayerControl, "control");
