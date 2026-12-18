import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { checkLayerProps, layerOptions, layerProps } from "./layer-props";
import { PointLayer as CorePointLayer } from "../core";

// OpenUI passes positional arguments, so a skipped optional slot arrives as null. Null means absent.
const present = (v: unknown) => v !== undefined && v !== null;
const exactlyOne = (p: { dataset?: string | null; query?: string | null }) => present(p.dataset) !== present(p.query);

const pointLayerProps = z
  .object({
    id: z.string().min(1).describe("Layer ID, unique within the map"),
    dataset: z
      .string()
      .min(1)
      .nullish()
      .describe("Dataset ID to draw, for example ds_stages_sample. Use this or query, not both."),
    query: z
      .string()
      .min(1)
      .nullish()
      .describe("Read-only SQL SELECT over dataset tables, for example to filter rows. Use this or dataset, not both."),
    radiusBy: z.string().min(1).nullish().describe("Numeric column that sets each point's size"),
    radiusRange: z
      .tuple([z.number().positive(), z.number().positive()])
      .nullish()
      .describe("Smallest and largest point radius in pixels, [min, max]"),
    colorBy: z
      .string()
      .min(1)
      .nullish()
      .describe("Column that sets each point's colour: numbers use a ramp, text uses categories"),
    tooltip: z
      .array(z.string().min(1))
      .nullish()
      .describe("Columns to show when a point is hovered; the first is the heading"),
    ...layerProps,
  })
  .strict()
  .refine(exactlyOne, { message: "Give exactly one of dataset or query" })
  .refine((p) => !p.radiusRange || p.radiusRange[0] <= p.radiusRange[1], {
    message: "radiusRange must be [min, max] with min at most max",
  })
  .superRefine((p, ctx) => checkLayerProps(p, ctx));

/** Readable problems. OpenUI's runtime check does not enforce refinements, so the component re-checks. */
function pointProblems(props: Record<string, unknown>): string[] {
  const parsed = pointLayerProps.safeParse(props);
  return parsed.success
    ? []
    : parsed.error.issues.map((i) => `${i.path.join(".") || "PointLayer"}: ${i.message}`);
}

/** Sites as sized, coloured points, from a dataset or a read-only query. Never coordinates. */
export const PointLayerDefinition = defineComponent({
  name: "PointLayer",
  props: pointLayerProps,
  description:
    "Points from a dataset (dataset ID) or a SQL query (query), sized by radiusBy and coloured by colorBy. Give exactly one of dataset or query. Never pass coordinates.",
  component: ({ props }) => {
    const problems = pointProblems(props as Record<string, unknown>);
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
    const opt = <T,>(v: T | null | undefined): T | undefined => v ?? undefined;
    return createElement(CorePointLayer, {
      id: props.id,
      dataset: opt(props.dataset),
      query: opt(props.query),
      radiusBy: opt(props.radiusBy),
      radiusRange: opt(props.radiusRange) as [number, number] | undefined,
      colorBy: opt(props.colorBy),
      tooltip: opt(props.tooltip),
      ...layerOptions(props),
    });
  },
});
