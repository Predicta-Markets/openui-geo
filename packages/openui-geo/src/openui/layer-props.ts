// The props every layer shares (OUG-20). One mixin, spread into each layer schema. Each schema keeps
// its own `id` rule (VectorLayer's LAYER_ID, PointLayer's non-empty string), so this file has no id.
// Public contract (rule 5): every prop here is optional and additive.
import { z } from "zod";
import type { LayerOptions } from "../core/layer-registry";

/** The zoom range MapLibre and this map support (GeoMap accepts 0 to 22). */
const zoom = z.number().min(0).max(22);

export const layerProps = {
  opacity: z
    .number()
    .min(0)
    .max(1)
    .nullish()
    .describe("Opacity from 0 (clear) to 1 (solid). Default 1. Users can change it too."),
  visible: z.boolean().nullish().describe("Show the layer. Default true. Users can hide it too."),
  order: z
    .number()
    .nullish()
    .describe("Position in the stack, lowest first. Without it, layers draw in the order they are listed."),
  beforeLabels: z
    .boolean()
    .nullish()
    .describe("Draw under the basemap's place labels. Default false."),
  minZoom: zoom.nullish().describe("Lowest zoom the layer shows at, 0 to 22"),
  maxZoom: zoom.nullish().describe("Highest zoom the layer shows at, 0 to 22"),
};

/** The values a layer schema holds, with nulls for skipped positional slots. */
export interface LayerPropValues {
  opacity?: number | null;
  minZoom?: number | null;
  maxZoom?: number | null;
}

/** Readable problems with the ranges a schema cannot enforce at runtime (OpenUI skips refinements). */
export function layerPropProblems(p: LayerPropValues): string[] {
  const problems: string[] = [];
  if (p.opacity !== undefined && p.opacity !== null && !(p.opacity >= 0 && p.opacity <= 1)) {
    problems.push("opacity: Use a number from 0 to 1");
  }
  if (p.minZoom != null && p.maxZoom != null && p.minZoom > p.maxZoom) {
    problems.push("minZoom: minZoom must be at most maxZoom");
  }
  return problems;
}

/** Adds the layer-prop checks to a schema object (refinements run in the schema, not at runtime). */
export function checkLayerProps(p: LayerPropValues, ctx: z.RefinementCtx): void {
  for (const problem of layerPropProblems(p)) {
    const [path, ...rest] = problem.split(": ");
    ctx.addIssue({ code: "custom", path: [path!], message: rest.join(": ") });
  }
}

/**
 * Turns the nulls OpenUI passes for skipped optional slots into absent values, for the core
 * components. Null means absent everywhere in this file.
 */
export function layerOptions(p: { [K in keyof LayerOptions]?: LayerOptions[K] | null }): LayerOptions {
  return {
    opacity: p.opacity ?? undefined,
    visible: p.visible ?? undefined,
    order: p.order ?? undefined,
    beforeLabels: p.beforeLabels ?? undefined,
    minZoom: p.minZoom ?? undefined,
    maxZoom: p.maxZoom ?? undefined,
  };
}
