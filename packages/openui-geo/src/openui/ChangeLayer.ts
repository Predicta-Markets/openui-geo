// OpenUI registration for ChangeLayer. The schema is public contract (rule 5). The dataset is a
// projection ID only: a coordinate, a GeoJSON object or SQL never passes the schema (rule 1).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { ChangeLayer as CoreChangeLayer, type ChangeLayerProps } from "../core/ChangeLayer";
import { registerGeoChild } from "./children";
import { checkLayerProps, layerOptions, layerProps } from "./layer-props";
import { LAYER_ID } from "./VectorLayer.schema";

/** A projection ID: `proj_` then lowercase letters, digits and underscores (the core checks the same). */
export const PROJECTION_ID = /^proj_[a-z0-9_]{1,64}$/;

// OpenUI passes positional arguments, so a skipped optional slot arrives as null. Null means absent.
const present = (v: unknown) => v !== undefined && v !== null;

export const changeLayerProps = z
  .object({
    id: z.string().regex(LAYER_ID, "Use lower-case letters, digits, _ or -, starting with a letter"),
    dataset: z
      .string()
      .regex(PROJECTION_ID, "Use a projection ID such as proj_wards_2030 (never coordinates or GeoJSON)")
      .describe("Projection ID to draw, for example proj_wards_2030. Never coordinates."),
    baselinePeriod: z
      .number()
      .int("Use a whole-number period, such as 2024")
      .describe("The period changes are measured from, for example 2024"),
    period: z
      .number()
      .int("Use a whole-number period, such as 2030")
      .nullish()
      .describe("The period shown. Default: the map's period (a TimeSlider sets it), else the latest period."),
    scenario: z
      .string()
      .min(1)
      .max(64)
      .nullish()
      .describe("Projection scenario, for example baseline, low or high. Default baseline."),
    measure: z
      .enum(["absolute", "percent"])
      .describe("absolute: the change in the value's units. percent: the change as a share of the baseline."),
    ...layerProps,
  })
  .strict()
  .superRefine((p, ctx) => checkLayerProps(p, ctx));

/** Readable problems. OpenUI's runtime check does not enforce refinements, so the component re-checks. */
function changeProblems(props: Record<string, unknown>): string[] {
  const parsed = changeLayerProps.safeParse(props);
  return parsed.success ? [] : parsed.error.issues.map((i) => `${i.path.join(".") || "ChangeLayer"}: ${i.message}`);
}

/** Null from a skipped optional slot means absent. */
const opt = <T,>(v: T | null | undefined): T | undefined => (present(v) ? (v as T) : undefined);

/** Areas coloured by their change between two periods of a projection, with signed labels. */
export const ChangeLayerDefinition = defineComponent({
  name: "ChangeLayer",
  props: changeLayerProps,
  description:
    "Colours each area of a projection by its change between baselinePeriod and period (or the map's period), on a blue-orange ramp centred on 0, with signed labels. measure is absolute or percent. Dataset is a projection ID (proj_), never coordinates. Projected values are dashed and marked Projected.",
  component: ({ props }) => {
    const problems = changeProblems(props as Record<string, unknown>);
    if (problems.length > 0) {
      return createElement(
        "div",
        {
          role: "alert",
          style: { border: "1px solid #e5e7eb", borderRadius: 12, padding: 16, color: "#991b1b", background: "#fff" },
        },
        createElement("strong", null, "This layer cannot be shown"),
        createElement(
          "ul",
          null,
          problems.map((p) => createElement("li", { key: p }, p)),
        ),
      );
    }
    const core: ChangeLayerProps = {
      id: props.id,
      dataset: props.dataset,
      baselinePeriod: props.baselinePeriod,
      period: opt(props.period),
      scenario: opt(props.scenario),
      measure: props.measure,
      ...layerOptions(props),
    };
    return createElement(CoreChangeLayer, core);
  },
});

registerGeoChild(ChangeLayerDefinition, "layer");
