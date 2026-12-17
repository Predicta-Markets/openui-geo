// Zod schema for VectorLayer. Public contract (rule 5): changes go in contract/ with a changeset.
// Rule 1: `dataset` is a dataset ID only. Coordinates and GeoJSON never pass this schema.
import { z } from "zod";
import { DATASET_ID } from "./ids";

/** A layer id: unique on the map; MapLegend refers to a layer by it. */
export const LAYER_ID = /^[a-z][a-z0-9_-]{0,63}$/;
/** A column name, as geo-server writes it into the tile properties. */
export const COLUMN = /^[a-z_][a-z0-9_]{0,62}$/;

const layerId = z.string().regex(LAYER_ID, "Use lower-case letters, digits, _ or -, starting with a letter");
const column = z.string().regex(COLUMN, "Use a lower-case column name");
const datasetId = z
  .string()
  .regex(DATASET_ID, "Use a dataset ID such as ds_wards (never coordinates or GeoJSON)");
const text = z.string().min(1).max(60);

export const SCALE_KINDS = ["sequential", "diverging", "categorical"] as const;

export const classesSchema = z
  .object({
    count: z.number().int().min(2).max(7),
    min: z.number(),
    max: z.number(),
  })
  .strict()
  .refine((c) => c.min < c.max, { message: "classes need min below max" });

export const breaksSchema = z
  .array(z.number())
  .min(2)
  .max(8)
  .refine((b) => b.every((v, i) => i === 0 || v > b[i - 1]!), {
    message: "breaks must be strictly ascending",
  });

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

export const vectorLayerProps = z
  .object({
    id: layerId.describe("Layer id, unique on the map. MapLegend uses it to refer to this layer."),
    dataset: datasetId.describe("Dataset ID (ds_ or proj_ prefix)"),
    colorBy: column.describe("Numeric column to colour by, or a text column for categorical"),
    scale: z.enum(SCALE_KINDS).describe("Colour scale: sequential, diverging (centred on 0) or categorical"),
    breaks: breaksSchema.optional().describe("Class boundaries, ascending numbers (2 to 8). Use with breaks or classes, not both"),
    classes: classesSchema.optional().describe("Equal-width classes: count (2 to 7), min and max. Diverging: min = -max, even count"),
    categories: z
      .array(text)
      .min(1)
      .max(4)
      .optional()
      .describe("Categories for a categorical scale, in colour order (1 to 4)"),
    filter: filterSchema.optional().describe("Simple condition on one column: column, op (eq, ne, lt, lte, gt, gte, in), value"),
    label: column.optional().describe("Column shown on each area in the hover tooltip"),
  })
  .strict()
  .superRefine((p, ctx) => {
    const hasBreaks = p.breaks !== undefined;
    const hasClasses = p.classes !== undefined;
    if (p.scale === "categorical") {
      if (hasBreaks || hasClasses) {
        ctx.addIssue({ code: "custom", path: ["scale"], message: "A categorical scale takes categories, not breaks or classes" });
      }
      if (p.categories === undefined) {
        ctx.addIssue({ code: "custom", path: ["categories"], message: "A categorical scale needs categories" });
      } else if (new Set(p.categories).size !== p.categories.length) {
        ctx.addIssue({ code: "custom", path: ["categories"], message: "Categories must be unique" });
      }
      return;
    }
    if (p.categories !== undefined) {
      ctx.addIssue({ code: "custom", path: ["categories"], message: "Categories are only for a categorical scale" });
    }
    if (hasBreaks === hasClasses) {
      ctx.addIssue({ code: "custom", path: ["breaks"], message: "Give exactly one of breaks or classes" });
    }
    if (p.scale === "diverging") {
      if (p.breaks && !p.breaks.includes(0)) {
        ctx.addIssue({ code: "custom", path: ["breaks"], message: "A diverging scale needs 0 among its breaks" });
      }
      if (p.classes && (p.classes.min !== -p.classes.max || p.classes.count % 2 !== 0)) {
        ctx.addIssue({ code: "custom", path: ["classes"], message: "A diverging scale needs min = -max and an even count" });
      }
    }
  });

export type VectorLayerProps = z.infer<typeof vectorLayerProps>;
