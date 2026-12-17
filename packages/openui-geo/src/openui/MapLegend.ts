// OpenUI registration for MapLegend. The schema is the ticket's: `title` and `layer` required,
// `units` optional and short. It is part of the public contract (rule 5).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { MapLegend as CoreMapLegend } from "../core/MapLegend";
import { registerGeoChild } from "./children";
import { LAYER_ID } from "./VectorLayer.schema";

export const mapLegendProps = z
  .object({
    title: z.string().min(1).max(60).describe("Legend heading, sentence case"),
    layer: z
      .string()
      .regex(LAYER_ID, "Use the VectorLayer id")
      .describe("The VectorLayer's id. The legend reads that layer's colours."),
    units: z.string().max(12).optional().describe("Short unit such as % shown on the first and last label"),
  })
  .strict();

export const MapLegend = defineComponent({
  name: "MapLegend",
  props: mapLegendProps,
  description:
    "A key for one VectorLayer's colours, placed bottom-right on the map. Names the layer by its id.",
  component: ({ props }) => {
    const parsed = mapLegendProps.safeParse(props);
    if (!parsed.success) {
      return createElement(
        "div",
        { role: "alert", style: { color: "#991b1b", fontSize: 12 } },
        parsed.error.issues.map((i) => `${i.path.join(".") || "legend"}: ${i.message}`).join(" "),
      );
    }
    return createElement(CoreMapLegend, parsed.data);
  },
});

registerGeoChild(MapLegend, "control");
