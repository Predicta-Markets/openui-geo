// Zod schema for VectorLayer. Public contract (rule 5): changes go in contract/ with a changeset.
// Rule 1: `dataset` is a dataset ID only. Coordinates and GeoJSON never pass this schema.
import { z } from "zod";
import { DATASET_ID } from "./ids";

/** A layer id: unique on the map; MapLegend refers to a layer by it. */
export const LAYER_ID = /^[a-z][a-z0-9_-]{0,63}$/;
/** A column name, as geo-server writes it into the tile properties. */
export const COLUMN = /^[a-z_][a-z0-9_]{0,62}$/;

/** The caps the palette can colour (see `LIMITS` in src/core/scale.ts). */
const CAPS = {
  sequentialBreaks: [3, 6],
  sequentialClasses: [2, 5],
  divergingBreaks: [3, 7],
  divergingNegative: [1, 2],
  divergingPositive: [1, 4],
  categories: [1, 4],
} as const;

const layerId = z.string().regex(LAYER_ID, "Use lower-case letters, digits, _ or -, starting with a letter");
const column = z.string().regex(COLUMN, "Use a lower-case column name");
const datasetId = z
  .string()
  .regex(DATASET_ID, "Use a dataset ID such as ds_wards (never coordinates or GeoJSON)");

const FILTER_OPS = ["eq", "ne", "lt", "lte", "gt", "gte", "in"] as const;
const scalarValue = z.union([z.string().max(200), z.number(), z.boolean()]);
const listValue = z.union([z.array(z.string().max(200)).min(1).max(50), z.array(z.number()).min(1).max(50)]);

/** One simple condition, as an object. It is never SQL and never parsed as an expression. */
export const filterSchema = z
  .object({
    column,
    op: z.enum(FILTER_OPS),
    value: z.union([scalarValue, listValue]),
  })
  .strict()
  .superRefine((f, ctx) => {
    const isList = Array.isArray(f.value);
    if (f.op === "in" && !isList) {
      ctx.addIssue({ code: "custom", path: ["value"], message: "`in` takes a list of 1 to 50 values" });
    }
    if (f.op !== "in" && isList) {
      ctx.addIssue({ code: "custom", path: ["value"], message: `\`${f.op}\` takes one value, not a list` });
    }
    if (Array.isArray(f.value) && new Set(f.value.map((v) => typeof v)).size > 1) {
      ctx.addIssue({ code: "custom", path: ["value"], message: "A list holds only strings or only numbers" });
    }
    if (["lt", "lte", "gt", "gte"].includes(f.op) && typeof f.value === "boolean") {
      ctx.addIssue({ code: "custom", path: ["value"], message: "Use a number or a string to compare" });
    }
  });

const categories = z
  .array(z.union([z.string().min(1).max(60), z.number()]))
  .min(CAPS.categories[0])
  .max(CAPS.categories[1])
  .superRefine((c, ctx) => {
    if (new Set(c).size !== c.length) {
      ctx.addIssue({ code: "custom", message: "Categories must be unique" });
    }
    if (new Set(c.map((v) => typeof v)).size > 1) {
      ctx.addIssue({ code: "custom", message: "Categories must all be text or all be numbers" });
    }
  })
  .describe("Categories in colour order (1 to 4). Colour i goes to category i.");

const sequentialBreaks = z
  .array(z.number())
  .min(CAPS.sequentialBreaks[0])
  .max(CAPS.sequentialBreaks[1])
  .describe("Class boundaries, both outer ends included, ascending (3 to 6, so 2 to 5 classes)");

const divergingBreaks = z
  .array(z.number())
  .min(CAPS.divergingBreaks[0])
  .max(CAPS.divergingBreaks[1])
  .describe("Class boundaries, ascending, including 0 (3 to 7); 1 or 2 classes below 0, 1 to 4 above");

const sequentialClasses = z
  .object({
    count: z.number().int().min(CAPS.sequentialClasses[0]).max(CAPS.sequentialClasses[1]),
    min: z.number(),
    max: z.number(),
  })
  .strict()
  .describe("Equal-width classes: count (2 to 5), min and max");

const divergingClasses = z
  .object({
    count: z.union([z.literal(2), z.literal(4)]),
    min: z.number(),
    max: z.number(),
  })
  .strict()
  .describe("Equal-width classes centred on 0: count 2 or 4, min = -max");

/** Shared by every scale: the fields that are the same whatever the colour scale is. */
const common = {
  id: layerId.describe("Layer id, unique on the map. MapLegend uses it to refer to this layer."),
  dataset: datasetId.describe("Dataset ID (ds_ or proj_ prefix)"),
  colorBy: column.describe("Column to colour by: a number for sequential or diverging, a value for categorical"),
  filter: filterSchema.optional().describe("Simple condition on one column: column, op (eq, ne, lt, lte, gt, gte, in), value"),
  label: column.optional().describe("Column shown on each area in the hover tooltip"),
};

/** Exactly one of breaks or classes, and 0 among the breaks of a diverging scale. */
function checkNumeric(
  p: { breaks?: number[]; classes?: { min: number; max: number } },
  kind: "sequential" | "diverging",
  ctx: z.RefinementCtx,
): void {
  if ((p.breaks === undefined) === (p.classes === undefined)) {
    ctx.addIssue({ code: "custom", path: ["breaks"], message: "Give exactly one of breaks or classes" });
  }
  if (p.breaks) {
    if (p.breaks.some((v, i) => i > 0 && !(v > p.breaks![i - 1]!))) {
      ctx.addIssue({ code: "custom", path: ["breaks"], message: "breaks must be strictly ascending" });
    }
    if (kind === "diverging") {
      const zero = p.breaks.indexOf(0);
      const below = zero;
      const above = p.breaks.length - 1 - zero;
      if (zero < 0) {
        ctx.addIssue({ code: "custom", path: ["breaks"], message: "A diverging scale needs 0 among its breaks" });
      } else if (below < CAPS.divergingNegative[0] || below > CAPS.divergingNegative[1] || above < CAPS.divergingPositive[0] || above > CAPS.divergingPositive[1]) {
        ctx.addIssue({
          code: "custom",
          path: ["breaks"],
          message: "A diverging scale takes 1 or 2 classes below 0 and 1 to 4 above it",
        });
      }
    }
  }
  if (p.classes && !(p.classes.min < p.classes.max)) {
    ctx.addIssue({ code: "custom", path: ["classes"], message: "classes need min below max" });
  }
  if (kind === "diverging" && p.classes && p.classes.min !== -p.classes.max) {
    ctx.addIssue({ code: "custom", path: ["classes"], message: "A diverging scale needs min = -max" });
  }
}

const sequentialLayer = z
  .object({
    ...common,
    scale: z.literal("sequential"),
    breaks: sequentialBreaks.optional(),
    classes: sequentialClasses.optional(),
  })
  .strict()
  .superRefine((p, ctx) => checkNumeric(p, "sequential", ctx));

const divergingLayer = z
  .object({
    ...common,
    scale: z.literal("diverging"),
    breaks: divergingBreaks.optional(),
    classes: divergingClasses.optional(),
  })
  .strict()
  .superRefine((p, ctx) => checkNumeric(p, "diverging", ctx));

const categoricalLayer = z
  .object({
    ...common,
    scale: z.literal("categorical"),
    categories,
  })
  .strict();

/**
 * The VectorLayer props. A discriminated union on `scale`: numeric scales take breaks or classes,
 * a categorical scale takes categories, and each rejects the others.
 */
export const vectorLayerProps = z.discriminatedUnion("scale", [sequentialLayer, divergingLayer, categoricalLayer]);

export type VectorLayerProps = z.infer<typeof vectorLayerProps>;
export const SCALE_KINDS = ["sequential", "diverging", "categorical"] as const;
