import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { checkLayerProps, layerOptions, layerProps } from "./layer-props";
import { HexLayer as CoreHexLayer } from "../core";

// OpenUI passes positional arguments, so a skipped optional slot arrives as null. Null means absent.
const present = (v: unknown) => v !== undefined && v !== null;
const exactlyOne = (p: { dataset?: string | null; query?: string | null }) => present(p.dataset) !== present(p.query);

const hexLayerProps = z
  .object({
    id: z.string().min(1).describe("Layer ID, unique within the map"),
    dataset: z
      .string()
      .min(1)
      .nullish()
      .describe(
        "Dataset ID to aggregate, for example ds_stages_sample. Use this or query, not both. Must be a file dataset with a WGS84 geometry point column; PostGIS datasets are not supported for HexLayer yet.",
      ),
    query: z
      .string()
      .min(1)
      .nullish()
      .describe(
        "Read-only SQL SELECT that returns a WGS84 geometry point column, for example to filter points first. Use this or dataset, not both. PostGIS datasets are not supported for HexLayer yet.",
      ),
    resolution: z
      .number()
      .int()
      .min(4)
      .max(10)
      .nullish()
      .describe("H3 cell size, from 4 (largest cells) to 10 (smallest). Default 8."),
    metric: z
      .string()
      .min(1)
      .nullish()
      .describe("Numeric column to aggregate, or count for the number of points. Default count."),
    aggregation: z
      .enum(["count", "sum", "mean", "max"])
      .nullish()
      .describe("How the points in a cell combine: count, sum, mean or max. Default count."),
    ...layerProps,
  })
  .strict()
  .refine(exactlyOne, { message: "Give exactly one of dataset or query" })
  .refine((p) => !p.aggregation || p.aggregation === "count" || (p.metric !== undefined && p.metric !== null && p.metric !== "count"), {
    message: "aggregation sum, mean and max need a metric column",
  })
  .superRefine((p, ctx) => checkLayerProps(p, ctx));

/** Readable problems. OpenUI's runtime check does not enforce refinements, so the component re-checks. */
function hexProblems(props: Record<string, unknown>): string[] {
  const parsed = hexLayerProps.safeParse(props);
  return parsed.success
    ? []
    : parsed.error.issues.map((i) => `${i.path.join(".") || "HexLayer"}: ${i.message}`);
}

/** Points aggregated into H3 hexagons on the server, from a dataset or a read-only query. Never coordinates. */
export const HexLayerDefinition = defineComponent({
  name: "HexLayer",
  props: hexLayerProps,
  description:
    "Points aggregated into H3 hexagon cells, from a dataset (dataset ID) or a SQL query (query). Set resolution (4 to 10, default 8), metric and aggregation (count, sum, mean or max). Give exactly one of dataset or query. Never pass coordinates.",
  component: ({ props }) => {
    const problems = hexProblems(props as Record<string, unknown>);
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
    return createElement(CoreHexLayer, {
      id: props.id,
      dataset: opt(props.dataset),
      query: opt(props.query),
      resolution: opt(props.resolution),
      metric: opt(props.metric),
      aggregation: opt(props.aggregation),
      ...layerOptions(props),
    });
  },
});
