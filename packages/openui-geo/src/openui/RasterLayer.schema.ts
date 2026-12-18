// Zod schema for RasterLayer. Public contract (rule 5): changes go in contract/ with a changeset.
// Rule 1: `dataset` is a dataset ID only; coordinates and URLs never pass this schema.
// The colormap list and the band expression rules are the server's (geo-server raster.rs); they
// are shared with core, and a test runs them against the server's own list.
import { z } from "zod";
import { formatRescaleNumber } from "../core/tilejson";
import { RASTER_COLORMAPS } from "../core/raster-colormaps";
import { bandExpressionProblem } from "../core/raster-expression";
import { DATASET_ID } from "./ids";
import { checkLayerProps, layerProps } from "./layer-props";
import { LAYER_ID } from "./VectorLayer.schema";

/** The longest a range value may be once written in plain decimals (geo-server's MAX_NUMBER_LEN). */
export const MAX_RANGE_NUMBER_LEN = 32;

const layerId = z.string().regex(LAYER_ID, "Use lower-case letters, digits, _ or -, starting with a letter");
const datasetId = z
  .string()
  .regex(DATASET_ID, "Use a dataset ID such as ds_rainfall (never coordinates, GeoJSON or a URL)");

/** `[min, max]`: finite, min below max, and each value short enough to send in plain decimals. */
const range = z
  .tuple([z.number(), z.number()])
  .superRefine((r, ctx) => {
    if (!r.every(Number.isFinite)) {
      ctx.addIssue({ code: "custom", message: "Range values must be finite numbers" });
      return;
    }
    if (!(r[0] < r[1])) {
      ctx.addIssue({ code: "custom", message: "Range minimum must be below the maximum" });
    }
    if (r.some((v) => formatRescaleNumber(v).length > MAX_RANGE_NUMBER_LEN)) {
      ctx.addIssue({
        code: "custom",
        message: `Each range value must be at most ${MAX_RANGE_NUMBER_LEN} characters in plain decimals (no exponent form)`,
      });
    }
  })
  .describe("Range [min, max] in data units, min below max. Values outside it take the end colours.");

const bandExpression = z
  .string()
  .superRefine((e, ctx) => {
    const problem = bandExpressionProblem(e);
    if (problem) ctx.addIssue({ code: "custom", message: problem });
  })
  .describe("Band expression such as (b2-b1)/(b2+b1): band references b1, b2, numbers, + - * / and parentheses");

/**
 * The props OpenUI and the contract see. One flat object, like VectorLayer's, so the same rules run
 * here and in the component (`rasterLayerProps.safeParse` in RasterLayer.ts).
 */
export const rasterLayerProps = z
  .object({
    // Required keys first, optional ones last, so a model can pass positional arguments and stop early.
    id: layerId.describe("Layer id, unique on the map. MapLegend uses it to refer to this layer."),
    dataset: datasetId.describe("Raster dataset ID (ds_ prefix)"),
    colormap: z.enum(RASTER_COLORMAPS).describe("Colormap: blues, viridis, rdbu or openui"),
    range,
    // OpenUI passes positional arguments, so a skipped optional slot arrives as null. Null means absent.
    bandExpression: bandExpression.nullish(),
    units: z.string().max(12).nullish().describe("Short unit shown on the legend, such as mm or %"),
    ...layerProps,
  })
  .strict()
  .superRefine((p, ctx) => checkLayerProps(p, ctx));

export type RasterLayerProps = z.infer<typeof rasterLayerProps>;
