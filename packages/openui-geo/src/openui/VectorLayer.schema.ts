// Zod schema for VectorLayer. Public contract (rule 5): changes go in contract/ with a changeset.
// Rule 1: `dataset` is a dataset ID only. Coordinates and GeoJSON never pass this schema.
import { z } from "zod";
import { BOUNDARY_ID, DATASET_ID } from "./ids";
import { checkLayerProps, layerProps } from "./layer-props";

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

const boundaryId = z
  .string()
  .regex(BOUNDARY_ID, "Use a boundary ID such as bnd_ke_adm3_2022 (never coordinates or a dataset ID)");
/**
 * Boundary IDs, coarse to fine, for a layer that switches its level by zoom (OUG-32). `dataset` is
 * the data at the finest level; each coarser level shows values summed up from it.
 */
const levelList = z
  .array(boundaryId)
  .min(2, "Give 2 to 4 boundaries, coarse to fine")
  .max(4, "Give 2 to 4 boundaries, coarse to fine")
  .superRefine((ids, ctx) => {
    if (new Set(ids).size !== ids.length) ctx.addIssue({ code: "custom", message: "Levels must be unique" });
  })
  .describe(
    "Boundary IDs, coarse to fine (2 to 4), each the parent of the next. Zoom switches the level, and the labels and legend title follow it. dataset is the data at the finest level. Coarser levels show rolled-up counts: sums, not estimates.",
  );

const FILTER_OPS = ["eq", "ne", "lt", "lte", "gt", "gte", "in"] as const;
const scalarValue = z.union([z.string().max(200), z.number(), z.boolean()]);
// List values become MapLibre `match` labels, which must be strings or integers.
const matchNumber = z.number().int("Use whole numbers in a list (map match labels must be integers)");
const listValue = z.union([z.array(z.string().max(200)).min(1).max(50), z.array(matchNumber).min(1).max(50)]);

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
    // MapLibre's `match` rejects a repeated label, so a list must not repeat a value.
    if (Array.isArray(f.value) && new Set<string | number>(f.value).size !== f.value.length) {
      ctx.addIssue({ code: "custom", path: ["value"], message: "List values must be unique" });
    }
    if (["lt", "lte", "gt", "gte"].includes(f.op) && typeof f.value === "boolean") {
      ctx.addIssue({ code: "custom", path: ["value"], message: "Use a number or a string to compare" });
    }
  });

const categories = z
  .array(z.union([z.string().min(1).max(60), matchNumber]))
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
  levels: levelList.optional(),
  ...layerProps,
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
  .superRefine((p, ctx) => {
    checkNumeric(p, "sequential", ctx);
    checkLayerProps(p, ctx);
  });

const divergingLayer = z
  .object({
    ...common,
    scale: z.literal("diverging"),
    breaks: divergingBreaks.optional(),
    classes: divergingClasses.optional(),
  })
  .strict()
  .superRefine((p, ctx) => {
    checkNumeric(p, "diverging", ctx);
    checkLayerProps(p, ctx);
  });

const categoricalLayer = z
  .object({
    ...common,
    scale: z.literal("categorical"),
    categories,
  })
  .strict()
  .superRefine((p, ctx) => checkLayerProps(p, ctx));

/**
 * The rules: a discriminated union on `scale`. Numeric scales take breaks or classes, a categorical
 * scale takes categories, and each rejects the others. The component re-runs this on every render.
 */
export const vectorLayerRules = z.discriminatedUnion("scale", [sequentialLayer, divergingLayer, categoricalLayer]);

export const SCALE_KINDS = ["sequential", "diverging", "categorical"] as const;

/**
 * The props OpenUI and the contract see. OpenUI needs a plain object (it maps positional arguments
 * onto its keys), so this is one object with every key; `superRefine` runs `vectorLayerRules`, so
 * the same rules apply. The JSON Schema in the contract therefore does not show the `oneOf`.
 */
export const vectorLayerProps = z
  .object({
    // Required keys first, optional ones last, so a model can pass positional arguments and stop early.
    id: common.id,
    dataset: common.dataset,
    colorBy: common.colorBy,
    scale: z.enum(SCALE_KINDS).describe("Colour scale: sequential, diverging (centred on 0) or categorical"),
    breaks: z
      .array(z.number())
      .min(3)
      .max(7)
      .optional()
      .describe("Class boundaries, both outer ends included, ascending. Sequential: 3 to 6. Diverging: 3 to 7, with 0 among them. Use breaks or classes, not both"),
    classes: z
      .object({ count: z.number().int().min(2).max(5), min: z.number(), max: z.number() })
      .strict()
      .optional()
      .describe("Equal-width classes: count (sequential 2 to 5; diverging 2 or 4), min and max (diverging: min = -max)"),
    categories: categories.optional(),
    filter: common.filter,
    label: common.label,
    levels: common.levels,
    ...layerProps,
  })
  .strict()
  .superRefine((p, ctx) => {
    const rules = vectorLayerRules.safeParse(p);
    if (rules.success) return;
    for (const issue of rules.error.issues) {
      ctx.addIssue({ code: "custom", path: issue.path, message: issue.message });
    }
  });

export type VectorLayerProps = z.infer<typeof vectorLayerRules>;
