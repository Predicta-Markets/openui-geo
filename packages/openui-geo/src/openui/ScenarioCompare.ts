// OpenUI registration for ScenarioCompare: two layer configs on one view, swiped or side by side.
// Top-level: it holds two maps, so it is not a GeoMap child. Hosts that want it as the root pass
// `root: "ScenarioCompare"` to geoLibrary. Public contract (rule 5): a new component is additive
// (minor). Rule 1: `dataset` is a dataset ID; the scale fields are checked by the VectorLayer rules.
import { defineComponent } from "@openuidev/react-lang";
import { createElement } from "react";
import { z } from "zod";
import { ScenarioCompare as CoreScenarioCompare } from "../core/ScenarioCompare";
import { BASEMAP_NAMES } from "../core/basemaps";
import { DATASET_ID } from "./ids";
import { PERIOD_VALUE, SCENARIO_NAME } from "./scenario";
import { vectorLayerRules } from "./VectorLayer.schema";

const COLUMN = /^[a-z_][a-z0-9_]{0,62}$/;

/** One side of the comparison: a dataset, and the scenario or period it shows. */
const side = z
  .object({
    dataset: z
      .string()
      .regex(DATASET_ID, "Use a dataset ID such as ds_wards or proj_rainfall (never coordinates or GeoJSON)")
      .describe("Dataset ID. A side may use the same dataset as the other side, or a different one."),
    scenario: SCENARIO_NAME.nullish().describe("Scenario to show: low, baseline, high or a named scenario"),
    period: PERIOD_VALUE.nullish().describe("Period to show: a four-digit year or an ISO date"),
  })
  .strict();

const sideLabel = z.string().min(1).max(60);

export const scenarioCompareProps = z
  .object({
    left: side.describe("The left side: a dataset and the scenario or period it shows"),
    right: side.describe("The right side: a dataset and the scenario or period it shows"),
    colorBy: z.string().regex(COLUMN, "Use a lower-case column name").describe("Column to colour by, the same on both sides"),
    scale: z
      .enum(["sequential", "diverging", "categorical"])
      .describe("Colour scale, shared by both sides so they compare on one scale"),
    breaks: z
      .array(z.number())
      .min(3)
      .max(7)
      .nullish()
      .describe("Class boundaries, ascending, both outer ends included. Use breaks or classes, not both"),
    classes: z
      .object({ count: z.number().int().min(2).max(5), min: z.number(), max: z.number() })
      .strict()
      .nullish()
      .describe("Equal-width classes: count, min and max (diverging: count 2 or 4, min = -max)"),
    categories: z
      .array(z.union([z.string().min(1).max(60), z.number().int()]))
      .min(1)
      .max(4)
      .nullish()
      .describe("Categories in colour order, for a categorical scale"),
    label: z.string().regex(COLUMN, "Use a lower-case column name").nullish().describe("Column shown on each area in the tooltip"),
    labels: z
      .object({ left: sideLabel.nullish(), right: sideLabel.nullish() })
      .strict()
      .nullish()
      .describe("Captions for the two sides. Default: the scenario name, else the period, else the dataset name"),
    mode: z.enum(["swipe", "split"]).nullish().describe("swipe: one map with a draggable divider. split: two maps side by side. Default swipe; users can switch"),
    center: z
      .tuple([z.number().min(-180).max(180), z.number().min(-90).max(90)])
      .nullish()
      .describe("Shared view centre as [longitude, latitude]"),
    zoom: z.number().min(0).max(22).nullish().describe("Shared initial zoom, 0 to 22"),
    basemap: z.enum(BASEMAP_NAMES).nullish().describe("Named basemap style"),
  })
  .strict()
  .superRefine((p, ctx) => {
    const same =
      p.left.dataset === p.right.dataset && (p.left.scenario ?? null) === (p.right.scenario ?? null) && (p.left.period ?? null) === (p.right.period ?? null);
    if (same) {
      ctx.addIssue({
        code: "custom",
        path: ["right"],
        message: "left and right show the same view. Give them different scenarios, periods or datasets",
      });
    }
    // The scale fields follow the same rules as VectorLayer's (one breaks or classes, 0 in a diverging
    // scale, categories for categorical). Nulls mean absent, so they are removed before the check.
    const style = Object.fromEntries(
      Object.entries({
        id: "compare",
        dataset: p.left.dataset,
        colorBy: p.colorBy,
        scale: p.scale,
        breaks: p.breaks ?? undefined,
        classes: p.classes ?? undefined,
        categories: p.categories ?? undefined,
        label: p.label ?? undefined,
      }).filter(([, v]) => v !== undefined),
    );
    const rules = vectorLayerRules.safeParse(style);
    if (!rules.success) {
      for (const issue of rules.error.issues) {
        ctx.addIssue({ code: "custom", path: issue.path, message: issue.message });
      }
    }
  });

export const ScenarioCompare = defineComponent({
  name: "ScenarioCompare",
  props: scenarioCompareProps,
  description:
    "Compares two views of the same or different datasets on one map: swipe with a draggable divider, or two maps side by side with a shared view. Each side is a dataset ID with a scenario (low, baseline, high or a named one) or a period (a year or date). Switching is local: it never calls the model and never registers a dataset. Top level: not inside a GeoMap.",
  component: ({ props }) => {
    const parsed = scenarioCompareProps.safeParse(props);
    if (!parsed.success) {
      return createElement(
        "div",
        { role: "alert", style: { color: "#991b1b", fontSize: 12 } },
        parsed.error.issues.map((i) => `${i.path.join(".") || "compare"}: ${i.message}`).join(" "),
      );
    }
    const p = parsed.data;
    return createElement(CoreScenarioCompare, {
      left: { dataset: p.left.dataset, scenario: p.left.scenario ?? undefined, period: p.left.period ?? undefined },
      right: { dataset: p.right.dataset, scenario: p.right.scenario ?? undefined, period: p.right.period ?? undefined },
      colorBy: p.colorBy,
      scale: p.scale,
      breaks: p.breaks ?? undefined,
      classes: p.classes ?? undefined,
      categories: p.categories ?? undefined,
      label: p.label ?? undefined,
      labels: p.labels ? { left: p.labels.left ?? undefined, right: p.labels.right ?? undefined } : undefined,
      mode: p.mode ?? undefined,
      center: p.center ?? undefined,
      zoom: p.zoom ?? undefined,
      basemap: p.basemap ?? undefined,
    });
  },
});
