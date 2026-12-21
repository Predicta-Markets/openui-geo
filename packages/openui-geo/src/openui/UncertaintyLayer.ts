// OpenUI registration for UncertaintyLayer. The schema is public contract (rule 5). The dataset is a
// projection ID only: a coordinate, a GeoJSON object or SQL never passes the schema (rule 1).
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { UncertaintyLayer as CoreUncertaintyLayer, type UncertaintyLayerProps } from "../core/UncertaintyLayer";
import { registerGeoChild } from "./children";
import { PROJECTION_ID } from "./ChangeLayer";
import { checkLayerProps, layerOptions, layerProps } from "./layer-props";
import { LAYER_ID } from "./VectorLayer.schema";

// OpenUI passes positional arguments, so a skipped optional slot arrives as null. Null means absent.
const present = (v: unknown) => v !== undefined && v !== null;

/** A column name: a plain identifier, the same rule the core checks before it reaches SQL. */
const COLUMN = /^[A-Za-z_][A-Za-z0-9_]{0,62}$/;

export const uncertaintyLayerProps = z
  .object({
    id: z.string().regex(LAYER_ID, "Use lower-case letters, digits, _ or -, starting with a letter"),
    dataset: z
      .string()
      .regex(PROJECTION_ID, "Use a projection ID such as proj_wards_2030 (never coordinates or GeoJSON)")
      .describe("Projection ID to draw, for example proj_wards_2030. Never coordinates."),
    lowField: z
      .string()
      .regex(COLUMN, "Use a column name: letters, digits and _, not starting with a digit")
      .nullish()
      .describe("The projection column with each area's low bound. Default low."),
    highField: z
      .string()
      .regex(COLUMN, "Use a column name: letters, digits and _, not starting with a digit")
      .nullish()
      .describe("The projection column with each area's high bound. Default high."),
    style: z
      .enum(["hatch", "fade"])
      .nullish()
      .describe("hatch: diagonal lines over the wide areas. fade: the wide areas fade out in proportion to their width. Default hatch."),
    threshold: z
      .number()
      .positive("Use a positive number")
      .nullish()
      .describe(
        "The relative width, (high − low) / value, above which an area counts as wide. Default: the 75th percentile of the areas' widths.",
      ),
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
    ...layerProps,
  })
  .strict()
  .superRefine((p, ctx) => checkLayerProps(p, ctx));

/** Readable problems. OpenUI's runtime check does not enforce refinements, so the component re-checks. */
function uncertaintyProblems(props: Record<string, unknown>): string[] {
  const parsed = uncertaintyLayerProps.safeParse(props);
  return parsed.success ? [] : parsed.error.issues.map((i) => `${i.path.join(".") || "UncertaintyLayer"}: ${i.message}`);
}

/** Null from a skipped optional slot means absent. */
const opt = <T,>(v: T | null | undefined): T | undefined => (present(v) ? (v as T) : undefined);

/** Areas where a projection's low-to-high range is wide, hatched or faded. Projected values only. */
export const UncertaintyLayerDefinition = defineComponent({
  name: "UncertaintyLayer",
  props: uncertaintyLayerProps,
  description:
    "Shows where a projection is uncertain: areas whose low-to-high range is wide relative to their value are hatched (style hatch) or faded (style fade). threshold sets what counts as wide; the default is the 75th percentile of the areas' widths. Follows the period and scenario. Draws nothing for an observed period with no range. Dataset is a projection ID (proj_), never coordinates. Its key, Wide scenario range, appears in MapLegend.",
  component: ({ props }) => {
    const problems = uncertaintyProblems(props as Record<string, unknown>);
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
    const core: UncertaintyLayerProps = {
      id: props.id,
      dataset: props.dataset,
      lowField: opt(props.lowField),
      highField: opt(props.highField),
      style: opt(props.style),
      threshold: opt(props.threshold),
      period: opt(props.period),
      scenario: opt(props.scenario),
      ...layerOptions(props),
    };
    return createElement(CoreUncertaintyLayer, core);
  },
});

registerGeoChild(UncertaintyLayerDefinition, "layer");
